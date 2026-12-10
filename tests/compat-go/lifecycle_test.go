package compat

import (
	"context"
	"fmt"
	"net/http"
	"strings"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

// Lifecycle tests change VM power state and need snapshot/commit support.
// They run only with DICER_LIFECYCLE=1.

func waitStatus(t *testing.T, c *slicer.SlicerClient, host, want string) {
	t.Helper()
	eventually(t, 2*time.Minute, func() error {
		if got := nodeStatus(t, c, host); got != want {
			return fmt.Errorf("status of %s = %q, want %q", host, got, want)
		}
		return nil
	})
}

func waitAgent(t *testing.T, c *slicer.SlicerClient, host string) {
	t.Helper()
	eventually(t, 2*time.Minute, func() error {
		_, err := c.GetAgentHealth(testCtx(t, 10*time.Second), host, true)
		return err
	})
}

func TestLifecyclePauseResume(t *testing.T) {
	requireLifecycle(t)
	c := newClient(nil)
	vm := createVM(t, c, slicer.SlicerCreateNodeRequest{})
	ctx := testCtx(t, 2*time.Minute)

	if err := c.PauseVM(ctx, vm.Hostname); err != nil {
		t.Fatalf("PauseVM: %v", err)
	}
	if s := nodeStatus(t, c, vm.Hostname); s != "Paused" {
		t.Errorf("status after pause = %q, want Paused", s)
	}
	short, cancel := context.WithTimeout(ctx, 20*time.Second)
	_, err := c.ExecBuffered(short, vm.Hostname, asRoot("true"))
	cancel()
	if err == nil || !strings.Contains(err.Error(), "409") {
		t.Errorf("exec on a paused VM err = %v, want 409", err)
	}
	if err := c.ResumeVM(ctx, vm.Hostname); err != nil {
		t.Fatalf("ResumeVM: %v", err)
	}
	if s := nodeStatus(t, c, vm.Hostname); s != "Running" {
		t.Errorf("status after resume = %q, want Running", s)
	}
	if out := sh(t, c, vm.Hostname, "echo back"); out != "back\n" {
		t.Errorf("exec after resume = %q", out)
	}
}

func TestLifecycleShutdownRelaunch(t *testing.T) {
	requireLifecycle(t)
	c := newClient(nil)
	vm := createVM(t, c, slicer.SlicerCreateNodeRequest{Persistent: true})
	ctx := testCtx(t, 5*time.Minute)
	marker := "disk-" + randSuffix()
	sh(t, c, vm.Hostname, "echo "+marker+" > /var/tmp/compat-marker && sync")

	// The Go SDK's default action is "reboot", which Slicer treats as the
	// graceful stop for Firecracker guests.
	if err := c.Shutdown(ctx, vm.Hostname, nil); err != nil {
		t.Fatalf("Shutdown: %v", err)
	}
	waitStatus(t, c, vm.Hostname, "Stopped")

	nodes, err := c.ListVMs(ctx)
	if err != nil {
		t.Fatalf("ListVMs: %v", err)
	}
	listed := false
	for _, n := range nodes {
		if n.Hostname == vm.Hostname {
			listed = true
			if !n.Persistent || n.Status != "Stopped" {
				t.Errorf("stopped node = %+v", n)
			}
		}
	}
	if !listed {
		t.Errorf("stopped persistent VM is not listed")
	}
	short, cancel := context.WithTimeout(ctx, 20*time.Second)
	if _, err := c.ExecBuffered(short, vm.Hostname, asRoot("true")); err == nil {
		t.Errorf("exec on a stopped VM succeeded")
	}
	cancel()

	r, err := c.RelaunchVM(ctx, vm.Hostname)
	if err != nil {
		t.Fatalf("RelaunchVM: %v", err)
	}
	if r.Hostname != vm.Hostname {
		t.Errorf("relaunch hostname = %q, want %q", r.Hostname, vm.Hostname)
	}
	waitAgent(t, c, vm.Hostname)
	if got := sh(t, c, vm.Hostname, "cat /var/tmp/compat-marker"); got != marker+"\n" {
		t.Errorf("marker after relaunch = %q, want %q", got, marker)
	}
	if s := nodeStatus(t, c, vm.Hostname); s != "Running" {
		t.Errorf("status after relaunch = %q", s)
	}
}

func TestLifecycleNonPersistentShutdownRemoves(t *testing.T) {
	requireLifecycle(t)
	c := newClient(nil)
	vm := createVM(t, c, slicer.SlicerCreateNodeRequest{})
	ctx := testCtx(t, 3*time.Minute)
	if err := c.Shutdown(ctx, vm.Hostname, &slicer.SlicerShutdownRequest{Action: "shutdown"}); err != nil {
		t.Fatalf("Shutdown: %v", err)
	}
	eventually(t, 2*time.Minute, func() error {
		_, err := c.DescribeVM(ctx, vm.Hostname)
		if err == nil {
			return fmt.Errorf("%s still exists", vm.Hostname)
		}
		return nil
	})
}

func TestLifecycleCommitFork(t *testing.T) {
	requireLifecycle(t)
	c := newClient(nil)
	vm := createVM(t, c, slicer.SlicerCreateNodeRequest{Persistent: true})
	ctx := testCtx(t, 5*time.Minute)
	marker := "commit-" + randSuffix()
	sh(t, c, vm.Hostname, "echo "+marker+" > /var/tmp/compat-commit && sync")

	// A running VM cannot take a disk commit.
	if _, err := c.CommitVM(ctx, vm.Hostname); !slicer.IsAPIStatus(err, http.StatusConflict) {
		t.Errorf("CommitVM(running) err = %v, want 409", err)
	}

	if err := c.Shutdown(ctx, vm.Hostname, nil); err != nil {
		t.Fatalf("Shutdown: %v", err)
	}
	waitStatus(t, c, vm.Hostname, "Stopped")

	label := "compat-" + randSuffix()
	commit, err := c.CommitVMWithOptions(ctx, vm.Hostname, slicer.SlicerCommitVMOptions{
		Mode: "disk", Tags: []string{label}, Labels: map[string]string{"suite": "compat-go"},
	})
	if err != nil {
		t.Fatalf("CommitVM: %v", err)
	}
	if !strings.HasPrefix(commit.CommitID, "cmt-") || commit.Status != "committed" || commit.Mode != "disk" {
		t.Errorf("commit = %+v", commit.SlicerCommitVMResponse)
	}
	t.Cleanup(func() {
		cctx, cancel := context.WithTimeout(context.Background(), time.Minute)
		defer cancel()
		if _, err := c.DeleteCommit(cctx, commit.CommitID); err != nil {
			t.Logf("cleanup: DeleteCommit(%s): %v", commit.CommitID, err)
		}
	})

	commits, err := c.ListCommits(ctx, slicer.SlicerCommitListOptions{Tags: []string{label}})
	if err != nil {
		t.Fatalf("ListCommits: %v", err)
	}
	if len(commits) != 1 || commits[0].CommitID != commit.CommitID || commits[0].SourceHostname != vm.Hostname {
		t.Errorf("ListCommits(tag) = %+v", commits)
	}

	fork, err := commit.Fork(ctx, slicer.WithTags("compat-fork", vmTag), slicer.WithTimeout(2*time.Minute))
	if err != nil {
		t.Fatalf("Fork: %v", err)
	}
	t.Cleanup(func() { deleteVM(t, c, fork.Hostname) })
	if fork.Hostname == "" || fork.Hostname == vm.Hostname || fork.Status != "forked" {
		t.Errorf("fork = %+v", *fork)
	}
	if got := sh(t, c, fork.Hostname, "cat /var/tmp/compat-commit"); got != marker+"\n" {
		t.Errorf("fork sees %q, want %q", got, marker)
	}
	if hn := strings.TrimSpace(sh(t, c, fork.Hostname, "hostname")); hn != fork.Hostname && realGuest() {
		t.Errorf("fork guest hostname = %q, want %q (hostname fix-up)", hn, fork.Hostname)
	}
	d, err := c.DescribeVM(ctx, fork.Hostname)
	if err != nil {
		t.Fatalf("DescribeVM(fork): %v", err)
	}
	if d.ParentCommitID != commit.CommitID && d.CommitID != commit.CommitID {
		t.Errorf("fork describe has no commit lineage: commit_id=%q parent_commit_id=%q", d.CommitID, d.ParentCommitID)
	}
}

func TestLifecycleSuspendRestore(t *testing.T) {
	requireLifecycle(t)
	requireRealGuest(t) // memory snapshots need a VMM
	c := newClient(nil)
	vm := createVM(t, c, slicer.SlicerCreateNodeRequest{Persistent: true})
	ctx := testCtx(t, 5*time.Minute)
	marker := "mem-" + randSuffix()
	// /dev/shm is tmpfs: the marker survives only if memory is restored.
	sh(t, c, vm.Hostname, "printf "+marker+" > /dev/shm/compat-marker")

	for i := 0; i < 2; i++ {
		if err := c.SuspendVM(ctx, vm.Hostname); err != nil {
			t.Fatalf("SuspendVM (#%d): %v", i, err)
		}
		if err := c.RestoreVMWithOptions(ctx, vm.Hostname, slicer.SlicerRestoreVMOptions{
			Wait: slicer.SlicerRestoreVMWaitAgent, Timeout: time.Minute,
		}); err != nil {
			t.Fatalf("RestoreVMWithOptions (#%d): %v", i, err)
		}
		// No polling: wait=agent must guarantee readiness.
		res, err := c.ExecBuffered(ctx, vm.Hostname, asRoot("cat", "/dev/shm/compat-marker"))
		if err != nil {
			t.Fatalf("exec right after restore (#%d): %v", i, err)
		}
		if res.Stdout != marker {
			t.Errorf("marker after restore (#%d) = %q, want %q", i, res.Stdout, marker)
		}
	}
	if s := nodeStatus(t, c, vm.Hostname); s != "Running" {
		t.Errorf("status after restore = %q", s)
	}
}
