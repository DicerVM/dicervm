package compat

import (
	"context"
	"fmt"
	"os"
	"sort"
	"strings"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

func TestFS(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)
	dir := "/tmp/compat-fs-" + randSuffix()

	root, err := c.Stat(ctx, host, "/")
	if err != nil {
		t.Fatalf("Stat(/): %v", err)
	}
	if root.Type != "directory" {
		t.Errorf("Stat(/) type = %q", root.Type)
	}

	if err := c.Mkdir(ctx, host, slicer.SlicerFSMkdirRequest{Path: dir + "/a/b/c", Recursive: true, Mode: "0750"}); err != nil {
		t.Fatalf("Mkdir(recursive): %v", err)
	}
	st, err := c.Stat(ctx, host, dir+"/a/b/c")
	if err != nil {
		t.Fatalf("Stat(new dir): %v", err)
	}
	if st.Type != "directory" || st.Name != "c" {
		t.Errorf("Stat(new dir) = %+v", *st)
	}
	if st.Mode != "0750" {
		t.Errorf("mkdir mode = %q, want 0750", st.Mode)
	}
	if st.Mtime.IsZero() || time.Since(st.Mtime) > time.Hour {
		t.Errorf("mtime = %v, want recent", st.Mtime)
	}
	if err := c.Mkdir(ctx, host, slicer.SlicerFSMkdirRequest{Path: dir + "/x/y"}); err == nil {
		t.Errorf("non-recursive Mkdir with a missing parent succeeded")
	}

	if err := c.WriteFile(ctx, host, dir+"/a/file.txt", []byte("12345"), slicer.NonRootUser, slicer.NonRootUser, "0644"); err != nil {
		t.Fatalf("WriteFile: %v", err)
	}
	sh(t, c, host, "ln -s file.txt "+dir+"/a/link")

	entries, err := c.ReadDir(ctx, host, dir+"/a")
	if err != nil {
		t.Fatalf("ReadDir: %v", err)
	}
	got := map[string]slicer.SlicerFSInfo{}
	var names []string
	for _, e := range entries {
		got[e.Name] = e
		names = append(names, e.Name)
	}
	sort.Strings(names)
	if strings.Join(names, ",") != "b,file.txt,link" {
		t.Fatalf("ReadDir names = %v, want [b file.txt link]", names)
	}
	if got["b"].Type != "directory" || got["file.txt"].Type != "file" || got["link"].Type != "symlink" {
		t.Errorf("ReadDir types = %+v", entries)
	}
	if got["file.txt"].Size != 5 || got["file.txt"].Mode != "0644" {
		t.Errorf("file.txt = %+v", got["file.txt"])
	}

	if ok, err := c.Exists(ctx, host, dir+"/a/file.txt"); err != nil || !ok {
		t.Errorf("Exists(file) = %v, %v", ok, err)
	}
	if _, err := c.Stat(ctx, host, dir+"/nope"); !os.IsNotExist(err) {
		t.Errorf("Stat(missing) err = %v, want os.ErrNotExist", err)
	}

	if err := c.Remove(ctx, host, dir+"/a/file.txt", false); err != nil {
		t.Fatalf("Remove(file): %v", err)
	}
	if ok, _ := c.Exists(ctx, host, dir+"/a/file.txt"); ok {
		t.Errorf("file still exists after Remove")
	}
	if err := c.Remove(ctx, host, dir, false); err == nil {
		t.Errorf("non-recursive Remove of a non-empty directory succeeded")
	}
	if err := c.Remove(ctx, host, dir, true); err != nil {
		t.Fatalf("Remove(recursive): %v", err)
	}
	if _, err := c.Stat(ctx, host, dir); !os.IsNotExist(err) {
		t.Errorf("dir still exists after recursive Remove: %v", err)
	}
}

// TestFSWatch expects one create event. The SDK gives no signal when the
// watch is armed, so the test keeps creating new files until an event for
// one of them arrives.
func TestFSWatch(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	dir := "/tmp/compat-watch-" + randSuffix()
	sh(t, c, host, "mkdir -p "+dir)
	t.Cleanup(func() { sh(t, c, host, "rm -rf "+dir) })

	ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
	defer cancel()
	events, errs := c.WatchFS(ctx, host, slicer.SlicerFSWatchRequest{
		Paths:    []string{dir},
		Events:   []string{"create"},
		Patterns: []string{"*.txt"},
		OneShot:  true,
		Debounce: "50ms",
		Timeout:  "45s",
	})

	created := map[string]bool{}
	tick := time.NewTicker(500 * time.Millisecond)
	defer tick.Stop()
	i := 0
	for {
		select {
		case evt, ok := <-events:
			if !ok {
				t.Fatalf("watch stream closed without an event (created %d files)", len(created))
			}
			if evt.Type != "create" {
				t.Fatalf("event type = %q, want create: %+v", evt.Type, evt)
			}
			if !created[evt.Path] {
				t.Fatalf("event for unexpected path %q (created %v)", evt.Path, created)
			}
			if evt.ID == 0 {
				t.Errorf("event has no id")
			}
			if _, err := slicer.ParseFSWatchTimestamp(evt.Timestamp); err != nil || evt.Timestamp == "" {
				t.Errorf("event timestamp %q: %v", evt.Timestamp, err)
			}
			// one_shot: the server closes the stream after the first event.
			select {
			case extra, ok := <-events:
				if ok {
					t.Errorf("one_shot stream delivered a second event: %+v", extra)
				}
			case <-time.After(10 * time.Second):
				t.Errorf("one_shot stream did not close after the first event")
			}
			return
		case err, ok := <-errs:
			if ok && err != nil {
				t.Fatalf("watch error: %v", err)
			}
			errs = nil
		case <-tick.C:
			i++
			p := fmt.Sprintf("%s/f%d.txt", dir, i)
			sh(t, c, host, "touch "+p+" "+p+".ignored")
			created[p] = true
		case <-ctx.Done():
			t.Fatalf("no watch event within timeout")
		}
	}
}
