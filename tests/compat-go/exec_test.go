package compat

import (
	"bufio"
	"bytes"
	"errors"
	"io"
	"strings"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

func TestExecBuffered(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, 2*time.Minute)

	res, err := c.ExecBuffered(ctx, host, asDefault("uname", "-s"))
	if err != nil {
		t.Fatalf("ExecBuffered: %v", err)
	}
	if res.ExitCode != 0 || strings.TrimSpace(res.Stdout) != "Linux" {
		t.Fatalf("uname -s = %+v", res)
	}

	// stdout and stderr are kept apart; text stdio works too.
	req := asDefault("/bin/sh", "-c", "echo out; echo err >&2")
	req.Stdio = slicer.ExecStdioText
	res, err = c.ExecBuffered(ctx, host, req)
	if err != nil {
		t.Fatalf("ExecBuffered(text): %v", err)
	}
	if res.Stdout != "out\n" || res.Stderr != "err\n" {
		t.Errorf("stdout=%q stderr=%q", res.Stdout, res.Stderr)
	}

	// A missing program fails with a non-zero exit, not a transport error.
	res, err = c.ExecBuffered(ctx, host, asDefault("/no/such/binary"))
	if err != nil {
		t.Fatalf("ExecBuffered(missing): %v", err)
	}
	if res.ExitCode == 0 && res.Error == "" {
		t.Errorf("missing program reported success: %+v", res)
	}
}

func TestExecExitCode(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)

	res, err := c.ExecBuffered(ctx, host, asDefault("/bin/sh", "-c", "exit 7"))
	if err != nil {
		t.Fatalf("ExecBuffered: %v", err)
	}
	if res.ExitCode != 7 {
		t.Errorf("buffered exit code = %d, want 7", res.ExitCode)
	}

	// Streaming: RemoteCmd surfaces the code as an ExitError.
	cmd := c.Command(ctx, host, "/bin/sh", "-c", "echo before; exit 3")
	out, err := cmd.Output()
	var exitErr *slicer.ExitError
	if !errors.As(err, &exitErr) {
		t.Fatalf("Output err = %v, want *ExitError", err)
	}
	if exitErr.ExitCode() != 3 {
		t.Errorf("streaming exit code = %d, want 3", exitErr.ExitCode())
	}
	if string(out) != "before\n" {
		t.Errorf("stdout before exit = %q", out)
	}
}

func TestExecStreamingFrames(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)

	ch, err := c.Exec(ctx, host, asDefault("/bin/sh", "-c", "echo one; sleep 0.2; echo two"))
	if err != nil {
		t.Fatalf("Exec: %v", err)
	}
	var types []string
	var stdout strings.Builder
	for f := range ch {
		if f.Error != "" {
			t.Fatalf("frame error: %s", f.Error)
		}
		types = append(types, f.Type)
		if f.Type == "stdout" {
			stdout.WriteString(f.Data + f.Stdout)
		}
	}
	if len(types) < 3 || types[0] != "started" || types[len(types)-1] != "exit" {
		t.Errorf("frame types = %v, want started ... exit", types)
	}
	if stdout.String() != "one\ntwo\n" {
		t.Errorf("stdout = %q", stdout.String())
	}
}

func TestExecUser(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)

	res, err := c.ExecBuffered(ctx, host, asRoot("id", "-u"))
	if err != nil || (realGuest() && strings.TrimSpace(res.Stdout) != "0") {
		t.Errorf("uid=0: id -u = %q, err %v", res.Stdout, err)
	}
	res, err = c.ExecBuffered(ctx, host, asDefault("id", "-u"))
	if err != nil {
		t.Fatalf("default user: %v", err)
	}
	if uid := strings.TrimSpace(res.Stdout); uid == "" || (uid == "0" && realGuest()) {
		t.Errorf("default user: id -u = %q, want a non-root uid", uid)
	}

	// cwd "~" is the default user's home.
	req := asDefault("/bin/sh", "-c", `[ "$(pwd)" = "$HOME" ] && echo same`)
	req.Cwd = "~"
	res, err = c.ExecBuffered(ctx, host, req)
	if err != nil || strings.TrimSpace(res.Stdout) != "same" {
		t.Errorf("cwd=~: %q err %v", res.Stdout, err)
	}
}

func TestExecEnvCwdShell(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)

	req := asDefault("/bin/sh", "-c", `printf '%s|%s|%s' "$FOO" "$BAR" "$(pwd)"`)
	req.Env = []string{"FOO=bar", "BAR=with space"}
	req.Cwd = "/tmp"
	res, err := c.ExecBuffered(ctx, host, req)
	if err != nil {
		t.Fatalf("env/cwd: %v", err)
	}
	if res.Stdout != "bar|with space|/tmp" {
		t.Errorf("env/cwd stdout = %q", res.Stdout)
	}

	// Shell mode: the command string is interpreted by the shell.
	req = slicer.SlicerExecRequest{
		Command: `echo "$FOO" | tr a-z A-Z; echo $((6*7))`,
		Shell:   "/bin/bash",
		Env:     []string{"FOO=shell"},
		UID:     slicer.NonRootUser,
		GID:     slicer.NonRootUser,
	}
	res, err = c.ExecBuffered(ctx, host, req)
	if err != nil {
		t.Fatalf("shell: %v", err)
	}
	if res.Stdout != "SHELL\n42\n" {
		t.Errorf("shell stdout = %q", res.Stdout)
	}

	// Arguments are passed verbatim when no shell is set.
	res, err = c.ExecBuffered(ctx, host, asDefault("printf", "%s\n", "$HOME", "a b"))
	if err != nil {
		t.Fatalf("args: %v", err)
	}
	if res.Stdout != "$HOME\na b\n" {
		t.Errorf("args stdout = %q", res.Stdout)
	}
}

func TestExecBinaryStdout(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)

	res, err := c.ExecBuffered(ctx, host, asDefault("/bin/sh", "-c", `printf '\000\001\377\376'`))
	if err != nil {
		t.Fatalf("ExecBuffered: %v", err)
	}
	if res.Stdout != "\x00\x01\xff\xfe" {
		t.Errorf("binary stdout = %q", res.Stdout)
	}
}

// TestExecStdinFullDuplex writes a line, waits for its echo while stdin is
// still open, and only then closes stdin. The daemon must stream response
// frames before the request body has ended.
func TestExecStdinFullDuplex(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)

	cmd := c.Command(ctx, host, "cat")
	cmd.UID, cmd.GID = slicer.NonRootUser, slicer.NonRootUser
	stdin, err := cmd.StdinPipe()
	if err != nil {
		t.Fatal(err)
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatalf("Start: %v", err)
	}
	lines := make(chan string, 4)
	go func() {
		r := bufio.NewReader(stdout)
		for {
			line, err := r.ReadString('\n')
			if line != "" {
				lines <- line
			}
			if err != nil {
				close(lines)
				return
			}
		}
	}()

	for _, msg := range []string{"ping 1\n", "ping 2\n"} {
		if _, err := io.WriteString(stdin, msg); err != nil {
			t.Fatalf("write stdin: %v", err)
		}
		select {
		case got := <-lines:
			if got != msg {
				t.Fatalf("echo = %q, want %q", got, msg)
			}
		case <-time.After(15 * time.Second):
			t.Fatalf("no echo of %q while stdin open: exec is not full duplex", msg)
		}
	}
	if err := stdin.Close(); err != nil {
		t.Fatalf("close stdin: %v", err)
	}
	for range lines {
	}
	if err := cmd.Wait(); err != nil {
		t.Fatalf("Wait after stdin EOF: %v", err)
	}
	if cmd.ProcessState == nil || !cmd.ProcessState.Success() {
		t.Errorf("process state = %v", cmd.ProcessState)
	}
}

func TestExecWithReader(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)

	payload := bytes.Repeat([]byte("0123456789abcdef"), 64*1024) // 1 MiB
	req := asDefault("sha256sum")
	req.Stdin = true
	ch, err := c.ExecWithReader(ctx, host, req, bytes.NewReader(payload))
	if err != nil {
		t.Fatalf("ExecWithReader: %v", err)
	}
	var out strings.Builder
	exited := false
	for f := range ch {
		if f.Error != "" {
			t.Fatalf("frame error: %s", f.Error)
		}
		if f.Type == "stdout" {
			out.WriteString(f.Data + f.Stdout)
		}
		if f.Type == "exit" {
			exited = true
			if f.ExitCode != 0 {
				t.Fatalf("exit code %d", f.ExitCode)
			}
		}
	}
	if !exited {
		t.Fatalf("no exit frame")
	}
	if got := strings.Fields(out.String()); len(got) == 0 || got[0] != sha256Hex(payload) {
		t.Errorf("sha256 of stdin = %q, want %s", out.String(), sha256Hex(payload))
	}
}
