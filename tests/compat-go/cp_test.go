package compat

import (
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

func sha256Hex(b []byte) string {
	sum := sha256.Sum256(b)
	return hex.EncodeToString(sum[:])
}

func writeLocal(t *testing.T, path, content string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

func readLocal(t *testing.T, path string) string {
	t.Helper()
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read local %s: %v", path, err)
	}
	return string(b)
}

// guestCat returns a guest file's contents (as root) or fails the test.
func guestCat(t *testing.T, c *slicer.SlicerClient, host, path string) string {
	t.Helper()
	// A separate client: ReadFile uses the legacy wire mode on purpose, and the
	// caller's client may be recording requests for requireCpV1.
	data, _, err := newClient(nil).ReadFile(testCtx(t, time.Minute), host, path)
	if err != nil {
		t.Fatalf("guest file %s: %v", path, err)
	}
	return string(data)
}

// requireCpV1 fails if any cp request fell back to a legacy wire mode. The
// SDK retries silently in legacy mode when the daemon answers
// "invalid mode: cp-v1-…", which would hide a missing cp-v1 implementation.
func requireCpV1(t *testing.T, rec *recorder) {
	t.Helper()
	n := 0
	for _, r := range rec.requests() {
		if !strings.HasSuffix(r.Path, "/cp") {
			continue
		}
		mode := ""
		if m := r.Query["mode"]; len(m) > 0 {
			mode = m[0]
		}
		n++
		if !strings.HasPrefix(mode, "cp-v1-") || len(r.Query["copy_semantics"]) == 0 {
			t.Errorf("%s %s used mode %q without cp-v1: the SDK fell back to legacy copy", r.Method, r.Path, mode)
		}
	}
	if n == 0 && strings.HasPrefix(baseURL(), "http") {
		t.Errorf("recorder saw no cp requests")
	}
}

func TestWriteReadFile(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)
	dir := "/tmp/compat-wf-" + randSuffix()

	data := []byte("hello\x00world\n")
	path := dir + "/a/b/file.bin" // parents must be created
	if err := c.WriteFile(ctx, host, path, data, slicer.NonRootUser, slicer.NonRootUser, "0640"); err != nil {
		t.Fatalf("WriteFile: %v", err)
	}
	got, mode, err := c.ReadFile(ctx, host, path)
	if err != nil {
		t.Fatalf("ReadFile: %v", err)
	}
	if string(got) != string(data) {
		t.Errorf("ReadFile = %q, want %q", got, data)
	}
	if mode != "0640" {
		t.Errorf("X-Slicer-File-Mode = %q, want 0640", mode)
	}
	st, err := c.Stat(ctx, host, path)
	if err != nil {
		t.Fatalf("Stat: %v", err)
	}
	if st.Mode != "0640" || st.Size != int64(len(data)) || st.Type != "file" {
		t.Errorf("Stat = %+v", *st)
	}
	// Owned by the default user, not root.
	if owner := strings.TrimSpace(sh(t, c, host, "stat -c %u "+path)); owner == "0" && realGuest() {
		t.Errorf("file written with NonRootUser is owned by root")
	}

	// Explicit root ownership.
	rootPath := dir + "/root.txt"
	if err := c.WriteFile(ctx, host, rootPath, []byte("r"), 0, 0, "0600"); err != nil {
		t.Fatalf("WriteFile(root): %v", err)
	}

	if _, _, err := c.ReadFile(ctx, host, dir+"/missing"); !os.IsNotExist(err) {
		t.Errorf("ReadFile(missing) err = %v, want os.ErrNotExist", err)
	}
	if _, _, err := c.ReadFile(ctx, host, dir); err == nil || !strings.Contains(err.Error(), "must specify a file not a directory") {
		t.Errorf("ReadFile(dir) err = %v, want 'must specify a file not a directory'", err)
	}
	sh(t, c, host, "rm -rf "+dir)
}

func TestCpToVMPlacement(t *testing.T) {
	host := sharedVM(t)
	rec := &recorder{}
	c := newClient(rec)
	ctx := testCtx(t, 2*time.Minute)
	gdir := "/tmp/compat-cpto-" + randSuffix()
	sh(t, c, host, "mkdir -p "+gdir+"/existing "+gdir+"/merge && echo x > "+gdir+"/afile")
	t.Cleanup(func() { sh(t, c, host, "rm -rf "+gdir) })

	local := t.TempDir()
	writeLocal(t, filepath.Join(local, "data.txt"), "data\n")
	writeLocal(t, filepath.Join(local, "srcdir", "a.txt"), "A")
	writeLocal(t, filepath.Join(local, "srcdir", "sub", "b.txt"), "B")
	file := filepath.Join(local, "data.txt")
	srcdir := filepath.Join(local, "srcdir")

	cp := func(src, dst, mode string) error {
		return c.CpToVM(ctx, host, src, dst, 0, 0, "", mode)
	}

	// File into an existing directory lands at dir/name.
	if err := cp(file, gdir+"/existing", "binary"); err != nil {
		t.Fatalf("file -> existing dir: %v", err)
	}
	if got := guestCat(t, c, host, gdir+"/existing/data.txt"); got != "data\n" {
		t.Errorf("existing/data.txt = %q", got)
	}
	// File to a new name lands exactly there, creating parents.
	if err := cp(file, gdir+"/new/parent/renamed.txt", "binary"); err != nil {
		t.Fatalf("file -> new path: %v", err)
	}
	guestCat(t, c, host, gdir+"/new/parent/renamed.txt")
	// Trailing slash means directory.
	if err := cp(file, gdir+"/slash/", "binary"); err != nil {
		t.Fatalf("file -> dir/: %v", err)
	}
	guestCat(t, c, host, gdir+"/slash/data.txt")
	// File over an existing file replaces it.
	if err := cp(file, gdir+"/afile", "binary"); err != nil {
		t.Fatalf("file -> existing file: %v", err)
	}
	if got := guestCat(t, c, host, gdir+"/afile"); got != "data\n" {
		t.Errorf("afile = %q after overwrite", got)
	}

	// Directory into an existing directory lands at dir/name.
	if err := cp(srcdir, gdir+"/existing", "tar"); err != nil {
		t.Fatalf("dir -> existing dir: %v", err)
	}
	if guestCat(t, c, host, gdir+"/existing/srcdir/a.txt") != "A" || guestCat(t, c, host, gdir+"/existing/srcdir/sub/b.txt") != "B" {
		t.Errorf("existing/srcdir contents wrong")
	}
	// Directory to a new path becomes that path.
	if err := cp(srcdir, gdir+"/fresh", "tar"); err != nil {
		t.Fatalf("dir -> new path: %v", err)
	}
	guestCat(t, c, host, gdir+"/fresh/a.txt")
	guestCat(t, c, host, gdir+"/fresh/sub/b.txt")
	// "srcdir/." merges the contents into an existing directory.
	if err := cp(srcdir+string(filepath.Separator)+".", gdir+"/merge", "tar"); err != nil {
		t.Fatalf("dir/. -> existing dir: %v", err)
	}
	guestCat(t, c, host, gdir+"/merge/a.txt")
	if ok, _ := c.Exists(ctx, host, gdir+"/merge/srcdir"); ok {
		t.Errorf("dir/. created a nested srcdir")
	}
	// A directory onto an existing file is an error.
	if err := cp(srcdir, gdir+"/afile", "tar"); err == nil {
		t.Errorf("dir -> existing file succeeded")
	}

	requireCpV1(t, rec)
}

func TestCpFromVMPlacement(t *testing.T) {
	host := sharedVM(t)
	rec := &recorder{}
	c := newClient(rec)
	ctx := testCtx(t, 2*time.Minute)
	gdir := "/tmp/compat-cpfrom-" + randSuffix()
	sh(t, c, host, "mkdir -p "+gdir+"/tree/sub && printf F > "+gdir+"/tree/f.txt && printf G > "+gdir+"/tree/sub/g.txt && chmod 0751 "+gdir+"/tree/f.txt")
	t.Cleanup(func() { sh(t, c, host, "rm -rf "+gdir) })

	local := t.TempDir()

	// File into an existing local directory keeps its name and guest mode.
	if err := c.CpFromVM(ctx, host, gdir+"/tree/f.txt", local, "", "binary"); err != nil {
		t.Fatalf("CpFromVM(file -> dir): %v", err)
	}
	if got := readLocal(t, filepath.Join(local, "f.txt")); got != "F" {
		t.Errorf("f.txt = %q", got)
	}
	if st, err := os.Stat(filepath.Join(local, "f.txt")); err == nil && st.Mode().Perm() != 0o751 {
		t.Errorf("f.txt mode = %o, want 751 (from X-Slicer-File-Mode)", st.Mode().Perm())
	}
	// File to a new local name.
	if err := c.CpFromVM(ctx, host, gdir+"/tree/f.txt", filepath.Join(local, "renamed"), "0600", "binary"); err != nil {
		t.Fatalf("CpFromVM(file -> new): %v", err)
	}
	readLocal(t, filepath.Join(local, "renamed"))

	// Directory into an existing local directory lands at dir/name.
	existing := filepath.Join(local, "existing")
	if err := os.Mkdir(existing, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := c.CpFromVM(ctx, host, gdir+"/tree", existing, "", "tar"); err != nil {
		t.Fatalf("CpFromVM(dir -> existing): %v", err)
	}
	if readLocal(t, filepath.Join(existing, "tree", "f.txt")) != "F" || readLocal(t, filepath.Join(existing, "tree", "sub", "g.txt")) != "G" {
		t.Errorf("existing/tree contents wrong")
	}
	// Directory to a new local path becomes that path.
	fresh := filepath.Join(local, "fresh")
	if err := c.CpFromVM(ctx, host, gdir+"/tree", fresh, "", "tar"); err != nil {
		t.Fatalf("CpFromVM(dir -> new): %v", err)
	}
	readLocal(t, filepath.Join(fresh, "sub", "g.txt"))
	// "dir/." copies the contents.
	contents := filepath.Join(local, "contents")
	if err := os.Mkdir(contents, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := c.CpFromVM(ctx, host, gdir+"/tree/.", contents, "", "tar"); err != nil {
		t.Fatalf("CpFromVM(dir/. -> existing): %v", err)
	}
	readLocal(t, filepath.Join(contents, "f.txt"))

	// Recursive mode picks file or directory from the source type.
	rfile := filepath.Join(local, "rfile")
	if err := c.CpFromVM(ctx, host, gdir+"/tree/sub/g.txt", rfile, "", "recursive"); err != nil {
		t.Fatalf("CpFromVM(recursive file): %v", err)
	}
	if readLocal(t, rfile) != "G" {
		t.Errorf("recursive file contents wrong")
	}
	rdir := filepath.Join(local, "rdir")
	if err := c.CpFromVM(ctx, host, gdir+"/tree", rdir, "", "recursive"); err != nil {
		t.Fatalf("CpFromVM(recursive dir): %v", err)
	}
	readLocal(t, filepath.Join(rdir, "sub", "g.txt"))

	// Missing source.
	if err := c.CpFromVM(ctx, host, gdir+"/missing", filepath.Join(local, "x"), "", "binary"); err == nil {
		t.Errorf("CpFromVM(missing) succeeded")
	}

	requireCpV1(t, rec)
}

func TestCpToVMChunked(t *testing.T) {
	requireRealGuest(t)
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, 5*time.Minute)

	ok, err := c.SupportsChunkedCopy(ctx, host)
	if err != nil {
		t.Fatalf("SupportsChunkedCopy: %v", err)
	}
	if !ok {
		t.Fatalf("guest has no /usr/local/bin/slicer-agent upload helper")
	}

	// ~70 MiB of random data: two chunks at the default 64 MiB chunk size.
	local := filepath.Join(t.TempDir(), "big.bin")
	f, err := os.Create(local)
	if err != nil {
		t.Fatal(err)
	}
	h := sha256.New()
	if _, err := io.CopyN(io.MultiWriter(f, h), rand.Reader, 70<<20+12345); err != nil {
		t.Fatal(err)
	}
	f.Close()
	want := hex.EncodeToString(h.Sum(nil))

	gdir := "/tmp/compat-chunked-" + randSuffix()
	sh(t, c, host, "mkdir -p "+gdir)
	t.Cleanup(func() { sh(t, c, host, "rm -rf "+gdir) })

	err = c.CpToVMChunked(ctx, host, local, gdir+"/", slicer.ChunkedCopyOptions{
		UID: 0, GID: 0, Permissions: "0644", Mode: "binary",
	})
	if err != nil {
		t.Fatalf("CpToVMChunked: %v", err)
	}
	out := sh(t, c, host, "sha256sum "+gdir+"/big.bin && ls -A "+gdir)
	if !strings.HasPrefix(out, want) {
		t.Errorf("guest sha256 = %q, want %s", out, want)
	}
	if strings.Contains(out, ".slicer-upload-") {
		t.Errorf("chunk staging directory left behind: %q", out)
	}
}
