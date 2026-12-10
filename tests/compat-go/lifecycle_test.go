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

// TestLifecycleMemoryCommitFork captures a running VM (mode memory) and forks
// it: each child resumes the source's processes, tmpfs and page cache, with
// its own hostname, address, machine-id and network.
func TestLifecycleMemoryCommitFork(t *testing.T) {
	requireLifecycle(t)
	requireRealGuest(t) // memory snapshots need a VMM
	c := newClient(nil)
	vm := createVM(t, c, slicer.SlicerCreateNodeRequest{Persistent: true})
	ctx := testCtx(t, 10*time.Minute)
	marker := "hot-" + randSuffix()
	// On disk (synced, and only in the page cache), in tmpfs, and a process.
	sh(t, c, vm.Hostname, "echo "+marker+" > /var/tmp/compat-hot-synced && sync && "+
		"echo "+marker+" > /var/tmp/compat-hot-cached && "+
		"printf "+marker+" > /dev/shm/compat-hot && "+
		"setsid -f sh -c 'exec sleep 4242' </dev/null >/dev/null 2>&1")
	pid := strings.TrimSpace(sh(t, c, vm.Hostname, "sleep 0.2; pgrep -o -f 'sleep 4242'"))
	srcMachineID := sh(t, c, vm.Hostname, "cat /etc/machine-id")

	label := "compat-hot-" + randSuffix()
	commit, err := c.CommitVMWithOptions(ctx, vm.Hostname, slicer.SlicerCommitVMOptions{
		Mode: "memory", Tags: []string{label},
	})
	if err != nil {
		t.Fatalf("CommitVM(memory): %v", err)
	}
	t.Cleanup(func() {
		cctx, cancel := context.WithTimeout(context.Background(), time.Minute)
		defer cancel()
		if _, err := c.DeleteCommit(cctx, commit.CommitID); err != nil {
			t.Logf("cleanup: DeleteCommit(%s): %v", commit.CommitID, err)
		}
	})
	if commit.Mode != "memory" || commit.ParentStatus != "running" || commit.Status != "committed" {
		t.Errorf("commit = %+v", commit.SlicerCommitVMResponse)
	}
	// The source keeps running with its state.
	if s := nodeStatus(t, c, vm.Hostname); s != "Running" {
		t.Errorf("source status after memory commit = %q", s)
	}
	if got := sh(t, c, vm.Hostname, "cat /dev/shm/compat-hot; echo after > /var/tmp/compat-hot-after"); got != marker {
		t.Errorf("source tmpfs after commit = %q", got)
	}
	commits, err := c.ListCommits(ctx, slicer.SlicerCommitListOptions{Tags: []string{label}})
	if err != nil || len(commits) != 1 || commits[0].Mode != "memory" {
		t.Errorf("ListCommits(tag) = %+v, %v", commits, err)
	}

	// Memory forks keep the captured shape and the identity fix-ups.
	if _, err := commit.Fork(ctx, slicer.WithRAMBytes(512<<20)); !slicer.IsAPIStatus(err, http.StatusBadRequest) {
		t.Errorf("Fork(ram change) err = %v, want 400", err)
	}
	if _, err := commit.Fork(ctx, slicer.WithFixups(slicer.SlicerForkFixupHostname)); !slicer.IsAPIStatus(err, http.StatusBadRequest) {
		t.Errorf("Fork(partial fixups) err = %v, want 400", err)
	}

	fork, err := commit.Fork(ctx, slicer.WithTags("compat-hot-fork", vmTag), slicer.WithTimeout(2*time.Minute))
	if err != nil {
		t.Fatalf("Fork: %v", err)
	}
	t.Cleanup(func() { deleteVM(t, c, fork.Hostname) })
	if fork.Mode != "memory" || fork.ChildStatus != "running" || fork.Hostname == vm.Hostname {
		t.Errorf("fork = %+v", *fork)
	}
	// No polling: wait=agent returns only after finalisation.
	res, err := c.ExecBuffered(ctx, fork.Hostname, asRoot("/bin/sh", "-c",
		"cat /var/tmp/compat-hot-synced /var/tmp/compat-hot-cached /dev/shm/compat-hot; echo; "+
			"tr '\\0' ' ' < /proc/"+pid+"/cmdline; echo; hostname; cat /etc/machine-id; "+
			"test -e /var/tmp/compat-hot-after && echo after-leaked || echo no-after"))
	if err != nil || res.ExitCode != 0 {
		t.Fatalf("exec in fork: %v %+v", err, res)
	}
	lines := strings.Split(res.Stdout, "\n")
	want := []string{marker, marker, marker, "sleep 4242 ", fork.Hostname}
	for i, w := range want {
		if at(lines, i) != w {
			t.Errorf("fork line %d = %q, want %q (output %q)", i, at(lines, i), w, res.Stdout)
		}
	}
	if at(lines, 5)+"\n" == srcMachineID {
		t.Errorf("fork kept the source's machine-id %q", srcMachineID)
	}
	if at(lines, 6) != "no-after" {
		t.Errorf("fork sees a file written in the source after the commit")
	}
	d, err := c.DescribeVM(ctx, fork.Hostname)
	if err != nil {
		t.Fatalf("DescribeVM(fork): %v", err)
	}
	if d.ForkFinalisationPending {
		t.Errorf("fork still pending finalisation after wait=agent")
	}
	addr := strings.Split(d.IP, "/")[0]
	if got := sh(t, c, fork.Hostname, "ip -4 -o addr show dev eth0"); addr == "" || !strings.Contains(got, " "+addr+"/") {
		t.Errorf("fork eth0 = %q, want address %s", got, d.IP)
	}
	// Out of quarantine: the gateway answers.
	sh(t, c, fork.Hostname, "gw=$(ip route show default | awk '{print $3}'); ping -c1 -W5 \"$gw\" >/dev/null")

	// A second, unwaited child is independent of the first.
	fork2, err := commit.Fork(ctx, slicer.WithWait(slicer.SlicerForkWaitNone), slicer.WithEphemeral(), slicer.WithTags(vmTag))
	if err != nil {
		t.Fatalf("Fork(wait=none): %v", err)
	}
	t.Cleanup(func() { deleteVM(t, c, fork2.Hostname) })
	if fork2.ChildStatus != "starting" {
		t.Errorf("fork2 child_status = %q, want starting", fork2.ChildStatus)
	}
	eventually(t, 2*time.Minute, func() error {
		d, err := c.DescribeVM(ctx, fork2.Hostname)
		if err != nil {
			return err
		}
		if d.ForkFinalisationPending {
			return fmt.Errorf("%s still pending finalisation", fork2.Hostname)
		}
		return nil
	})
	if hn := strings.TrimSpace(sh(t, c, fork2.Hostname, "hostname")); hn != fork2.Hostname {
		t.Errorf("fork2 hostname = %q", hn)
	}
	if id := sh(t, c, fork2.Hostname, "cat /etc/machine-id"); id == at(lines, 5)+"\n" || id == srcMachineID {
		t.Errorf("fork2 machine-id %q is not unique", id)
	}
}

func at(lines []string, i int) string {
	if i < len(lines) {
		return lines[i]
	}
	return ""
}
