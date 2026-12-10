package compat

import (
	"encoding/binary"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"
	"github.com/slicervm/sdk/shell"
)

func shellFrame(typ byte, payload []byte) []byte {
	b := make([]byte, 5+len(payload))
	b[0] = typ
	binary.BigEndian.PutUint32(b[1:5], uint32(len(payload)))
	copy(b[5:], payload)
	return b
}

// TestShell drives the interactive shell through the SDK's shell proxy
// handler, as a browser terminal would.
func TestShell(t *testing.T) {
	host := sharedVM(t)
	proxy := httptest.NewServer(shell.NewProxyHandler(shell.Options{
		BaseURL: baseURL(),
		Token:   token(),
		VMName:  host,
	}))
	defer proxy.Close()

	ctx := testCtx(t, time.Minute)
	ws, _, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(proxy.URL, "http"), nil)
	if err != nil {
		t.Fatalf("dial shell proxy: %v", err)
	}
	defer ws.CloseNow()

	size := make([]byte, 8)
	binary.BigEndian.PutUint32(size[0:4], 120)
	binary.BigEndian.PutUint32(size[4:8], 40)
	if err := ws.Write(ctx, websocket.MessageBinary, shellFrame(shell.FrameTypeWindowSize, size)); err != nil {
		t.Fatalf("write window size: %v", err)
	}
	// The quotes keep the terminal's echo of the input from matching.
	if err := ws.Write(ctx, websocket.MessageBinary, shellFrame(shell.FrameTypeData, []byte("echo mark\"\"er-$((40+2)); exit\n"))); err != nil {
		t.Fatalf("write data: %v", err)
	}

	var out strings.Builder
	sawClose := false
	var readErr error
	for !sawClose {
		typ, msg, err := ws.Read(ctx)
		if err != nil {
			readErr = err
			break
		}
		if typ != websocket.MessageBinary || len(msg) < 5 {
			continue
		}
		n := binary.BigEndian.Uint32(msg[1:5])
		if int(n) != len(msg)-5 {
			t.Fatalf("frame length %d does not match payload %d", n, len(msg)-5)
		}
		switch msg[0] {
		case shell.FrameTypeData:
			out.Write(msg[5:])
		case shell.FrameTypeSessionClose:
			sawClose = true
		}
	}
	if !strings.Contains(out.String(), "marker-42") {
		t.Errorf("shell output %q does not contain marker-42", out.String())
	}
	if !sawClose {
		t.Errorf("no SESSION_CLOSE frame after exit (read error: %v)", readErr)
	}
}
