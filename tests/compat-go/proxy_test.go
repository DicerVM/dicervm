package compat

import (
	"context"
	"os"
	"strings"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

// requireProxy skips unless DICER_PROXY=1: the egress proxy (`dicer proxy
// up`) must be running next to the daemon, sharing its state directory.
func requireProxy(t *testing.T) {
	t.Helper()
	requireDaemon(t)
	if os.Getenv("DICER_PROXY") != "1" {
		t.Skip("DICER_PROXY=1 not set; skipping egress proxy admin test")
	}
}

func TestProxyAdmin(t *testing.T) {
	requireProxy(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)
	sfx := randSuffix()
	name := "compat-px-" + sfx
	secret := "compat-px-secret-" + sfx

	created, err := c.CreateProxyClient(ctx, name, "")
	if err != nil {
		t.Fatalf("CreateProxyClient: %v", err)
	}
	t.Cleanup(func() {
		cctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		_ = c.DeleteProxyClient(cctx, name)
		_ = c.DeleteProxySecret(cctx, secret)
	})
	if created.Name != name || created.Token == "" || created.CreatedAt.IsZero() {
		t.Errorf("CreateProxyClient = %+v", created)
	}
	if _, err := c.CreateProxyClient(ctx, name, ""); err == nil || !strings.Contains(err.Error(), "409") {
		t.Errorf("duplicate CreateProxyClient err = %v, want 409", err)
	}
	own, err := c.CreateProxyClient(ctx, name+"-own", "compat-token-"+sfx)
	if err != nil {
		t.Fatalf("CreateProxyClient with token: %v", err)
	}
	if own.Token != "compat-token-"+sfx {
		t.Errorf("own token = %q", own.Token)
	}
	if err := c.DeleteProxyClient(ctx, name+"-own"); err != nil {
		t.Errorf("DeleteProxyClient: %v", err)
	}

	clients, err := c.ListProxyClients(ctx)
	if err != nil {
		t.Fatalf("ListProxyClients: %v", err)
	}
	found := false
	for _, pc := range clients {
		if pc.Name == name {
			found = true
		}
		if pc.Name == name+"-own" {
			t.Errorf("deleted client %s still listed", pc.Name)
		}
	}
	if !found {
		t.Errorf("client %s not listed in %+v", name, clients)
	}

	err = c.CreateProxySecret(ctx, slicer.CreateProxySecretRequest{
		Name: secret, Host: "api.example.com", Type: slicer.SecretTypeBearer, Value: "sk-compat",
	})
	if err != nil {
		t.Fatalf("CreateProxySecret: %v", err)
	}
	err = c.CreateProxySecret(ctx, slicer.CreateProxySecretRequest{
		Name: secret, Host: "api.example.com", Value: "again",
	})
	if err == nil || !strings.Contains(err.Error(), "409") {
		t.Errorf("duplicate CreateProxySecret err = %v, want 409", err)
	}
	err = c.CreateProxySecret(ctx, slicer.CreateProxySecretRequest{
		Name: secret, Host: "api.example.com", Type: slicer.SecretTypeBasic, Value: "user:pass", Force: true,
	})
	if err != nil {
		t.Errorf("CreateProxySecret force: %v", err)
	}
	secrets, err := c.ListProxySecrets(ctx)
	if err != nil {
		t.Fatalf("ListProxySecrets: %v", err)
	}
	var got *slicer.ProxySecret
	for i := range secrets {
		if secrets[i].Name == secret {
			got = &secrets[i]
		}
	}
	if got == nil || got.Type != slicer.SecretTypeBasic || got.Host != "api.example.com" || got.UpdatedAt.IsZero() {
		t.Errorf("listed secret = %+v", got)
	}

	if err := c.AddProxyAllow(ctx, slicer.AddProxyAllowRequest{
		Client: name, Host: "api.example.com", Secret: secret, Methods: []string{"GET"},
		Paths: []string{"/v1/*"}, TTLSeconds: 600,
	}); err != nil {
		t.Fatalf("AddProxyAllow: %v", err)
	}
	if err := c.AddProxyAllow(ctx, slicer.AddProxyAllowRequest{
		Client: name, Host: "registry.example.com", Ports: []int{5000, 8443},
	}); err != nil {
		t.Fatalf("AddProxyAllow ports: %v", err)
	}
	if err := c.AddProxyAllow(ctx, slicer.AddProxyAllowRequest{
		Client: name, Host: "db.example.com", Ports: []int{5432}, Passthrough: true,
	}); err != nil {
		t.Fatalf("AddProxyAllow passthrough: %v", err)
	}
	err = c.AddProxyAllow(ctx, slicer.AddProxyAllowRequest{
		Client: name, Host: "db.example.com", Passthrough: true, Secret: secret,
	})
	if err == nil || !strings.Contains(err.Error(), "400") {
		t.Errorf("passthrough with secret err = %v, want 400", err)
	}

	rules, err := c.ListProxyRules(ctx, name)
	if err != nil {
		t.Fatalf("ListProxyRules: %v", err)
	}
	if len(rules) != 3 {
		t.Fatalf("rules = %+v, want 3", rules)
	}
	r := rules[0]
	if r.Host != "api.example.com" || r.Secret != secret || len(r.Methods) != 1 || r.Methods[0] != "GET" ||
		len(r.Paths) != 1 || r.Expires.Before(time.Now().Add(500*time.Second)) {
		t.Errorf("rule 0 = %+v", r)
	}
	if len(rules[1].Ports) != 2 || !rules[1].Expires.IsZero() {
		t.Errorf("rule 1 = %+v", rules[1])
	}
	if !rules[2].Passthrough {
		t.Errorf("rule 2 = %+v", rules[2])
	}

	if err := c.RemoveProxyAllowByTuple(ctx, slicer.RemoveProxyAllowByTupleRequest{
		Client: name, Host: "API.example.com", Methods: []string{"get"}, Paths: []string{"/v1/*"},
	}); err != nil {
		t.Errorf("RemoveProxyAllowByTuple: %v", err)
	}
	err = c.RemoveProxyAllowByTuple(ctx, slicer.RemoveProxyAllowByTupleRequest{
		Client: name, Host: "api.example.com", Methods: []string{"GET"}, Paths: []string{"/v1/*"},
	})
	if err == nil || !strings.Contains(err.Error(), "404") {
		t.Errorf("second RemoveProxyAllowByTuple err = %v, want 404", err)
	}
	if err := c.RemoveProxyAllow(ctx, name, "registry.example.com"); err != nil {
		t.Errorf("RemoveProxyAllow: %v", err)
	}
	rules, err = c.ListProxyRules(ctx, name)
	if err != nil || len(rules) != 1 || rules[0].Host != "db.example.com" {
		t.Errorf("rules after revoke = %+v, %v", rules, err)
	}

	if err := c.DeleteProxySecret(ctx, secret); err != nil {
		t.Errorf("DeleteProxySecret: %v", err)
	}
	if err := c.DeleteProxySecret(ctx, secret); err == nil || !strings.Contains(err.Error(), "404") {
		t.Errorf("second DeleteProxySecret err = %v, want 404", err)
	}
	if err := c.DeleteProxyClient(ctx, name); err != nil {
		t.Errorf("DeleteProxyClient: %v", err)
	}
	if _, err := c.ListProxyRules(ctx, name); err == nil || !strings.Contains(err.Error(), "404") {
		t.Errorf("ListProxyRules after delete err = %v, want 404", err)
	}
}
