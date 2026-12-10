package compat

import (
	"context"
	"fmt"
	"io"
	"math/rand"
	"net/http"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
	"github.com/slicervm/sdk/forward"
)

// TestForward serves a file from python3's http.server inside the guest
// and fetches it through a local forward listener.
func TestForward(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, 2*time.Minute)

	port := 20000 + rand.Intn(20000) // the local runtime shares the host's ports
	dir := "/tmp/compat-fwd-" + randSuffix()
	body := "forwarded " + randSuffix() + "\n"
	sh(t, c, host, "mkdir -p "+dir)
	if err := c.WriteFile(ctx, host, dir+"/index.txt", []byte(body), slicer.NonRootUser, slicer.NonRootUser, "0644"); err != nil {
		t.Fatalf("WriteFile: %v", err)
	}

	bg, err := c.ExecBackground(ctx, host, slicer.ExecBackgroundRequest{
		Command: "python3",
		Args:    []string{"-m", "http.server", fmt.Sprint(port), "--bind", "127.0.0.1"},
		Cwd:     dir,
		UID:     slicer.NonRootUser,
		GID:     slicer.NonRootUser,
	})
	if err != nil {
		t.Fatalf("start http.server: %v", err)
	}
	t.Cleanup(func() {
		cctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		_, _ = c.ExecKill(cctx, host, bg.ExecID, slicer.KillOptions{Signal: "KILL"})
		_, _ = c.ExecWaitExit(cctx, host, bg.ExecID, 10*time.Second)
		_, _ = c.ExecDelete(cctx, host, bg.ExecID)
		sh(t, c, host, "rm -rf "+dir)
	})

	eventually(t, 30*time.Second, func() error {
		res, err := c.ExecBuffered(ctx, host, asDefault("bash", "-c", fmt.Sprintf("exec 3<>/dev/tcp/127.0.0.1/%d", port)))
		if err != nil {
			return err
		}
		if res.ExitCode != 0 {
			return fmt.Errorf("port %d not listening yet", port)
		}
		return nil
	})

	fwd, err := forward.Start(ctx, forward.Options{
		BaseURL: baseURL(),
		Token:   token(),
		VMName:  host,
		Specs:   []string{fmt.Sprintf("127.0.0.1:0:127.0.0.1:%d", port)},
	})
	if err != nil {
		t.Fatalf("forward.Start: %v", err)
	}
	defer fwd.Close()
	ls := fwd.Listeners()
	if len(ls) != 1 || ls[0].Port == 0 {
		t.Fatalf("listeners = %+v", ls)
	}

	// Several requests: each local connection is its own WebSocket.
	client := &http.Client{Timeout: 20 * time.Second, Transport: &http.Transport{DisableKeepAlives: true}}
	for i := 0; i < 3; i++ {
		res, err := client.Get(fmt.Sprintf("http://127.0.0.1:%d/index.txt", ls[0].Port))
		if err != nil {
			t.Fatalf("GET through forward (#%d): %v", i, err)
		}
		got, _ := io.ReadAll(res.Body)
		res.Body.Close()
		if res.StatusCode != http.StatusOK || string(got) != body {
			t.Fatalf("GET through forward (#%d) = %d %q, want 200 %q", i, res.StatusCode, got, body)
		}
	}
}
