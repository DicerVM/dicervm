package compat

import (
	"context"
	"encoding/base64"
	"errors"
	"strings"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

func findSecret(t *testing.T, c *slicer.SlicerClient, name string) *slicer.Secret {
	t.Helper()
	list, err := c.ListSecrets(testCtx(t, 30*time.Second))
	if err != nil {
		t.Fatalf("ListSecrets: %v", err)
	}
	for i := range list {
		if list[i].Name == name {
			return &list[i]
		}
	}
	return nil
}

func TestSecrets(t *testing.T) {
	requireDaemon(t)
	c := newClient(nil)
	ctx := testCtx(t, 3*time.Minute)
	name := "compat-secret-" + randSuffix()
	value := "s3cr3t value\n"

	err := c.CreateSecret(ctx, slicer.CreateSecretRequest{
		Name: name, Data: base64.StdEncoding.EncodeToString([]byte(value)), Permissions: "0640",
	})
	if err != nil {
		t.Fatalf("CreateSecret: %v", err)
	}
	t.Cleanup(func() {
		cctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		_ = c.DeleteSecret(cctx, name)
	})

	err = c.CreateSecret(ctx, slicer.CreateSecretRequest{Name: name, Data: base64.StdEncoding.EncodeToString([]byte("x"))})
	if !errors.Is(err, slicer.ErrSecretExists) {
		t.Errorf("duplicate CreateSecret err = %v, want ErrSecretExists (409)", err)
	}
	if err := c.CreateSecret(ctx, slicer.CreateSecretRequest{Name: name + "-bad", Data: "!!not base64!!"}); err == nil {
		_ = c.DeleteSecret(ctx, name+"-bad")
		t.Errorf("CreateSecret with invalid base64 succeeded")
	}

	s := findSecret(t, c, name)
	if s == nil {
		t.Fatalf("secret %s not listed", name)
	}
	if s.Size != int64(len(value)) || s.Permissions != "0640" {
		t.Errorf("listed secret = %+v, want size %d perms 0640", *s, len(value))
	}

	// A VM granted the secret sees it under /run/slicer/secrets.
	if realGuest() {
		vm := createVM(t, c, slicer.SlicerCreateNodeRequest{Secrets: []string{name}})
		path := "/run/slicer/secrets/" + name
		if got := sh(t, c, vm.Hostname, "cat "+path); got != value {
			t.Errorf("guest %s = %q, want %q", path, got, value)
		}
		if mode := strings.TrimSpace(sh(t, c, vm.Hostname, "stat -c %a "+path)); mode != "640" {
			t.Errorf("guest secret mode = %s, want 640", mode)
		}
	}

	updated := "rotated"
	if err := c.PatchSecret(ctx, name, slicer.UpdateSecretRequest{Data: base64.StdEncoding.EncodeToString([]byte(updated))}); err != nil {
		t.Fatalf("PatchSecret: %v", err)
	}
	if s := findSecret(t, c, name); s == nil || s.Size != int64(len(updated)) {
		t.Errorf("after PatchSecret: %+v", s)
	}

	if err := c.DeleteSecret(ctx, name); err != nil {
		t.Fatalf("DeleteSecret: %v", err)
	}
	if s := findSecret(t, c, name); s != nil {
		t.Errorf("secret still listed after delete: %+v", *s)
	}
}
