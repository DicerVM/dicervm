package compat

import (
	"context"
	"strings"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

func TestBackgroundExec(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, 2*time.Minute)

	bg, err := c.ExecBackground(ctx, host, slicer.ExecBackgroundRequest{
		Command: `i=0; while true; do i=$((i+1)); echo "tick $i"; echo "warn $i" >&2; sleep 0.2; done`,
		Shell:   "/bin/bash",
		UID:     slicer.NonRootUser,
		GID:     slicer.NonRootUser,
	})
	if err != nil {
		t.Fatalf("ExecBackground: %v", err)
	}
	if !strings.HasPrefix(bg.ExecID, "ex_") || bg.PID <= 0 || bg.StartedAt.IsZero() || bg.RingBytes != 1<<20 {
		t.Errorf("ExecBackground response = %+v (want ex_ id, pid, started_at, 1 MiB ring)", *bg)
	}

	list, err := c.ExecList(ctx, host)
	if err != nil {
		t.Fatalf("ExecList: %v", err)
	}
	found := false
	for _, e := range list {
		found = found || (e.ExecID == bg.ExecID && e.Running)
	}
	if !found {
		t.Errorf("ExecList %+v does not show %s running", list, bg.ExecID)
	}
	d, err := c.DescribeVM(ctx, host)
	if err != nil {
		t.Fatalf("DescribeVM: %v", err)
	}
	found = false
	for _, e := range d.BgExecs {
		found = found || e.ExecID == bg.ExecID
	}
	if !found {
		t.Errorf("DescribeVM bg_execs %+v missing %s", d.BgExecs, bg.ExecID)
	}

	// Running execs cannot be reaped.
	if _, err := c.ExecDelete(ctx, host, bg.ExecID); err == nil || !strings.Contains(err.Error(), "409") {
		t.Errorf("ExecDelete(running) err = %v, want 409", err)
	}

	// Follow logs until a few ticks have arrived, then kill from another
	// goroutine and expect the follow stream to end with an exit frame.
	logCtx, cancelLogs := context.WithTimeout(ctx, time.Minute)
	defer cancelLogs()
	frames, err := c.ExecLogs(logCtx, host, bg.ExecID, slicer.LogOptions{Follow: true})
	if err != nil {
		t.Fatalf("ExecLogs(follow): %v", err)
	}
	var stdout, stderr strings.Builder
	var lastID uint64
	killed := false
	sawExit := false
	for f := range frames {
		if f.ID != 0 {
			if f.ID <= lastID {
				t.Errorf("frame id %d not increasing (last %d)", f.ID, lastID)
			}
			lastID = f.ID
		}
		switch f.Type {
		case "stdout":
			stdout.WriteString(f.Data)
		case "stderr":
			stderr.WriteString(f.Data)
		case "exit":
			sawExit = true
		}
		if !killed && strings.Contains(stdout.String(), "tick 3\n") {
			killed = true
			k, err := c.ExecKill(ctx, host, bg.ExecID, slicer.KillOptions{Signal: "TERM", GraceMs: 2000})
			if err != nil {
				t.Fatalf("ExecKill: %v", err)
			}
			if k.ExecID != bg.ExecID || !strings.Contains(strings.ToUpper(k.SignalSent), "TERM") {
				t.Errorf("ExecKill = %+v", *k)
			}
		}
	}
	if !killed {
		t.Fatalf("follow stream ended before 3 ticks: stdout %q", stdout.String())
	}
	if !sawExit {
		t.Errorf("follow stream ended without an exit frame")
	}
	if !strings.Contains(stderr.String(), "warn 1\n") {
		t.Errorf("stderr frames missing: %q", stderr.String())
	}

	w, err := c.ExecWaitExit(ctx, host, bg.ExecID, 10*time.Second)
	if err != nil {
		t.Fatalf("ExecWaitExit: %v", err)
	}
	if w.Running || w.TimedOut {
		t.Errorf("ExecWaitExit = %+v, want exited", *w)
	}
	if w.Signal == "" && (w.ExitCode == nil || *w.ExitCode == 0) {
		t.Errorf("killed exec reports neither a signal nor a failing exit code: %+v", *w)
	}

	info, err := c.ExecInfo(ctx, host, bg.ExecID)
	if err != nil {
		t.Fatalf("ExecInfo: %v", err)
	}
	if info.Running || info.EndedAt == nil || info.BytesWritten == 0 || info.NextID == 0 {
		t.Errorf("ExecInfo after exit = %+v", *info)
	}

	// Replay without follow returns the ring and closes.
	frames, err = c.ExecLogs(ctx, host, bg.ExecID, slicer.LogOptions{})
	if err != nil {
		t.Fatalf("ExecLogs(replay): %v", err)
	}
	var replay strings.Builder
	for f := range frames {
		if f.Type == "stdout" {
			replay.WriteString(f.Data)
		}
	}
	if !strings.HasPrefix(replay.String(), "tick 1\n") {
		t.Errorf("replay = %q, want it to start at tick 1", replay.String())
	}

	r, err := c.ExecDelete(ctx, host, bg.ExecID)
	if err != nil {
		t.Fatalf("ExecDelete: %v", err)
	}
	if !r.Reaped || r.ExecID != bg.ExecID {
		t.Errorf("ExecDelete = %+v", *r)
	}
	if _, err := c.ExecInfo(ctx, host, bg.ExecID); err == nil || !strings.Contains(err.Error(), "410") {
		t.Errorf("ExecInfo after reap err = %v, want 410", err)
	}
	if _, err := c.ExecDelete(ctx, host, bg.ExecID); err == nil || !strings.Contains(err.Error(), "410") {
		t.Errorf("ExecDelete after reap err = %v, want 410", err)
	}
}

func TestBackgroundExecExitCode(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)

	bg, err := c.ExecBackground(ctx, host, slicer.ExecBackgroundRequest{
		Command: "/bin/sh", Args: []string{"-c", "echo done; exit 5"}, UID: 0, GID: 0,
	})
	if err != nil {
		t.Fatalf("ExecBackground: %v", err)
	}
	w, err := c.ExecWaitExit(ctx, host, bg.ExecID, 20*time.Second)
	if err != nil {
		t.Fatalf("ExecWaitExit: %v", err)
	}
	if w.Running || w.ExitCode == nil || *w.ExitCode != 5 {
		t.Errorf("ExecWaitExit = %+v, want exit 5", *w)
	}
	info, err := c.ExecInfo(ctx, host, bg.ExecID)
	if err != nil {
		t.Fatalf("ExecInfo: %v", err)
	}
	if info.Command != "/bin/sh" || len(info.Args) != 2 || (realGuest() && info.UID != 0) {
		t.Errorf("ExecInfo = %+v", *info)
	}
	if _, err := c.ExecDelete(ctx, host, bg.ExecID); err != nil {
		t.Errorf("ExecDelete: %v", err)
	}
}
