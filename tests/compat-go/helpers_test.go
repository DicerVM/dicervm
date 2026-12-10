package compat

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"fmt"
	"net/http"
	"os"
	"strings"
	"sync"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

// Environment:
//
//	SLICER_URL         daemon URL or unix socket path; tests skip when unset
//	SLICER_TOKEN       bearer token (or SLICER_TOKEN_FILE)
//	SLICER_HOST_GROUP  host group to launch VMs in (default sbox)
//	DICER_LIFECYCLE=1  enable the pause/shutdown/commit/suspend tests
//	DICER_PROXY=1      enable the egress proxy admin test (needs a host group with `proxy:`)
//	DICER_RUNTIME=local skip checks that need a real guest OS (default
//	                   user, secrets mount, slicer-agent upload helper)

const (
	vmCPUs = 1
	vmTag  = "dicer-compat-go"
)

var vmRAM = slicer.GiB(1)

var (
	sharedOnce sync.Once
	sharedHost string
	sharedErr  error
)

func TestMain(m *testing.M) {
	code := m.Run()
	if sharedHost != "" {
		ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
		_, err := newClient(nil).DeleteVMWithOptions(ctx, hostGroup(), sharedHost, &slicer.SlicerDeleteOptions{Force: true})
		cancel()
		if err != nil {
			fmt.Fprintf(os.Stderr, "cleanup: delete shared VM %s: %v\n", sharedHost, err)
		}
	}
	os.Exit(code)
}

func baseURL() string { return strings.TrimSpace(os.Getenv("SLICER_URL")) }

func token() string {
	if t := strings.TrimSpace(os.Getenv("SLICER_TOKEN")); t != "" {
		return t
	}
	if f := strings.TrimSpace(os.Getenv("SLICER_TOKEN_FILE")); f != "" {
		if b, err := os.ReadFile(f); err == nil {
			return strings.TrimSpace(string(b))
		}
	}
	return ""
}

func hostGroup() string {
	if g := strings.TrimSpace(os.Getenv("SLICER_HOST_GROUP")); g != "" {
		return g
	}
	return "sbox"
}

// requireDaemon skips the test unless SLICER_URL is set.
func requireDaemon(t *testing.T) {
	t.Helper()
	if baseURL() == "" {
		t.Skip("SLICER_URL not set; skipping live compatibility test")
	}
}

// realGuest reports whether VMs are real guests. Under dicerd's local
// runtime the agent runs on the host as the daemon's user.
func realGuest() bool { return os.Getenv("DICER_RUNTIME") != "local" }

func requireRealGuest(t *testing.T) {
	t.Helper()
	if !realGuest() {
		t.Skip("DICER_RUNTIME=local: needs a real guest")
	}
}

func requireLifecycle(t *testing.T) {
	t.Helper()
	requireDaemon(t)
	if os.Getenv("DICER_LIFECYCLE") != "1" {
		t.Skip("DICER_LIFECYCLE != 1; skipping lifecycle test")
	}
}

// recorder captures the method, path and query of every request the SDK
// sends, so tests can assert which wire mode was used (for example that
// cp-v1 was not silently downgraded to a legacy mode).
type recorder struct {
	mu   sync.Mutex
	reqs []recordedRequest
	next http.RoundTripper
}

type recordedRequest struct {
	Method string
	Path   string
	Query  map[string][]string
}

func (r *recorder) RoundTrip(req *http.Request) (*http.Response, error) {
	r.mu.Lock()
	r.reqs = append(r.reqs, recordedRequest{Method: req.Method, Path: req.URL.Path, Query: req.URL.Query()})
	r.mu.Unlock()
	return r.next.RoundTrip(req)
}

func (r *recorder) requests() []recordedRequest {
	r.mu.Lock()
	defer r.mu.Unlock()
	return append([]recordedRequest(nil), r.reqs...)
}

// newClient builds an SDK client. When rec is non-nil, it records requests.
// Recording only works for TCP URLs; the SDK replaces the transport for
// unix sockets.
func newClient(rec *recorder) *slicer.SlicerClient {
	hc := &http.Client{}
	if rec != nil {
		rec.next = http.DefaultTransport
		hc.Transport = rec
	}
	return slicer.NewSlicerClient(baseURL(), token(), "dicer-compat-go/1.0", hc)
}

func testCtx(t *testing.T, d time.Duration) context.Context {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), d)
	t.Cleanup(cancel)
	return ctx
}

func randSuffix() string {
	b := make([]byte, 4)
	_, _ = rand.Read(b)
	return hex.EncodeToString(b)
}

// createVM launches a VM with wait=agent and deletes it (force) on cleanup.
func createVM(t *testing.T, c *slicer.SlicerClient, req slicer.SlicerCreateNodeRequest) *slicer.SlicerCreateNodeResponse {
	t.Helper()
	if req.CPUs == 0 {
		req.CPUs = vmCPUs
	}
	if req.RamBytes == 0 {
		req.RamBytes = vmRAM
	}
	req.Tags = append(req.Tags, vmTag)
	ctx := testCtx(t, 3*time.Minute)
	vm, err := c.CreateVMWithOptions(ctx, hostGroup(), req, slicer.SlicerCreateNodeOptions{
		Wait:    slicer.SlicerCreateNodeWaitAgent,
		Timeout: 2 * time.Minute,
	})
	if err != nil {
		t.Fatalf("CreateVMWithOptions: %v", err)
	}
	if vm.Hostname == "" {
		t.Fatalf("create response has no hostname: %+v", vm)
	}
	t.Cleanup(func() { deleteVM(t, c, vm.Hostname) })
	return vm
}

func deleteVM(t *testing.T, c *slicer.SlicerClient, hostname string) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
	defer cancel()
	if _, err := c.DeleteVMWithOptions(ctx, hostGroup(), hostname, &slicer.SlicerDeleteOptions{Force: true}); err != nil &&
		!strings.Contains(err.Error(), "404") {
		t.Logf("cleanup: delete %s: %v", hostname, err)
	}
}

// sharedVM returns one VM reused by tests that do not change VM state.
// TestMain deletes it.
func sharedVM(t *testing.T) string {
	t.Helper()
	requireDaemon(t)
	sharedOnce.Do(func() {
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
		defer cancel()
		vm, err := newClient(nil).CreateVMWithOptions(ctx, hostGroup(), slicer.SlicerCreateNodeRequest{
			CPUs: vmCPUs, RamBytes: vmRAM, Tags: []string{vmTag, vmTag + "-shared"},
		}, slicer.SlicerCreateNodeOptions{Wait: slicer.SlicerCreateNodeWaitAgent, Timeout: 2 * time.Minute})
		if err != nil {
			sharedErr = err
			return
		}
		sharedHost = vm.Hostname
	})
	if sharedErr != nil {
		t.Fatalf("create shared VM: %v", sharedErr)
	}
	return sharedHost
}

// asRoot and asDefault build exec requests. The SDK sends uid=0 for a zero
// UID, so the zero value of SlicerExecRequest runs as root; NonRootUser
// leaves uid off the wire and selects the guest's default user.
func asRoot(cmd string, args ...string) slicer.SlicerExecRequest {
	return slicer.SlicerExecRequest{Command: cmd, Args: args, UID: 0, GID: 0}
}

func asDefault(cmd string, args ...string) slicer.SlicerExecRequest {
	return slicer.SlicerExecRequest{Command: cmd, Args: args, UID: slicer.NonRootUser, GID: slicer.NonRootUser}
}

// sh runs a /bin/sh script as root, fails the test on a non-zero exit, and
// returns stdout.
func sh(t *testing.T, c *slicer.SlicerClient, host, script string) string {
	t.Helper()
	res, err := c.ExecBuffered(testCtx(t, 2*time.Minute), host, asRoot("/bin/sh", "-c", script))
	if err != nil {
		t.Fatalf("exec %q: %v", script, err)
	}
	if res.ExitCode != 0 {
		t.Fatalf("exec %q: exit %d, stderr: %s, error: %s", script, res.ExitCode, res.Stderr, res.Error)
	}
	return res.Stdout
}

// eventually polls fn until it returns nil or the timeout passes.
func eventually(t *testing.T, timeout time.Duration, fn func() error) {
	t.Helper()
	deadline := time.Now().Add(timeout)
	var err error
	for time.Now().Before(deadline) {
		if err = fn(); err == nil {
			return
		}
		time.Sleep(250 * time.Millisecond)
	}
	t.Fatalf("condition not met within %s: %v", timeout, err)
}

func contains(list []string, want string) bool {
	for _, s := range list {
		if s == want {
			return true
		}
	}
	return false
}

func nodeStatus(t *testing.T, c *slicer.SlicerClient, host string) string {
	t.Helper()
	d, err := c.DescribeVM(testCtx(t, 30*time.Second), host)
	if err != nil {
		t.Fatalf("DescribeVM(%s): %v", host, err)
	}
	return d.Status
}
