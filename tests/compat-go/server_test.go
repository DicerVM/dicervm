package compat

import (
	"net/http"
	"runtime"
	"strings"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

func TestInfo(t *testing.T) {
	requireDaemon(t)
	info, err := newClient(nil).GetInfo(testCtx(t, 30*time.Second))
	if err != nil {
		t.Fatalf("GetInfo: %v", err)
	}
	if info.Platform != "linux" {
		t.Errorf("platform = %q, want linux", info.Platform)
	}
	if info.Arch != "amd64" && info.Arch != "arm64" {
		t.Errorf("arch = %q, want amd64 or arm64", info.Arch)
	}
	if strings.HasPrefix(baseURL(), "http://127.0.0.1") || strings.HasPrefix(baseURL(), "http://localhost") {
		if info.Arch != runtime.GOARCH {
			t.Errorf("arch = %q, local daemon should match GOARCH %q", info.Arch, runtime.GOARCH)
		}
	}
	if info.Version == "" {
		t.Errorf("version is empty")
	}
}

func TestHostGroups(t *testing.T) {
	requireDaemon(t)
	groups, err := newClient(nil).GetHostGroups(testCtx(t, 30*time.Second))
	if err != nil {
		t.Fatalf("GetHostGroups: %v", err)
	}
	var found *slicer.SlicerHostGroup
	for i := range groups {
		if groups[i].Name == hostGroup() {
			found = &groups[i]
		}
	}
	if found == nil {
		t.Fatalf("host group %q not in %+v", hostGroup(), groups)
	}
	if found.CPUs <= 0 || found.RamBytes <= 0 {
		t.Errorf("host group %q has no cpus/ram limits: %+v", found.Name, *found)
	}
}

func TestHealthz(t *testing.T) {
	requireDaemon(t)
	if !strings.HasPrefix(baseURL(), "http") {
		t.Skip("healthz check needs a TCP URL")
	}
	for _, method := range []string{http.MethodGet, http.MethodHead} {
		req, _ := http.NewRequestWithContext(testCtx(t, 10*time.Second), method, strings.TrimRight(baseURL(), "/")+"/healthz", nil)
		res, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatalf("%s /healthz: %v", method, err)
		}
		res.Body.Close()
		if res.StatusCode != http.StatusOK {
			t.Errorf("%s /healthz (no auth) = %d, want 200", method, res.StatusCode)
		}
	}
}

func TestAuthRejectsBadToken(t *testing.T) {
	requireDaemon(t)
	if token() == "" || !strings.HasPrefix(baseURL(), "http") {
		t.Skip("needs a TCP URL with auth enabled")
	}
	bad := slicer.NewSlicerClient(baseURL(), "not-the-token", "dicer-compat-go/1.0", nil)
	_, err := bad.GetHostGroups(testCtx(t, 10*time.Second))
	if !slicer.IsAPIStatus(err, http.StatusUnauthorized) {
		t.Fatalf("GetHostGroups with bad token: err = %v, want 401", err)
	}
}

func TestVMCreateListDescribeDelete(t *testing.T) {
	requireDaemon(t)
	c := newClient(nil)
	tag := "compat-list-" + randSuffix()
	vm := createVM(t, c, slicer.SlicerCreateNodeRequest{Tags: []string{tag}})

	if vm.HostGroup != "" && vm.HostGroup != hostGroup() {
		t.Errorf("create hostgroup = %q, want %q", vm.HostGroup, hostGroup())
	}
	if !strings.HasPrefix(vm.Hostname, hostGroup()+"-") {
		t.Errorf("hostname %q should be <group>-N", vm.Hostname)
	}
	if vm.IPAddress() == nil {
		t.Errorf("create response IP %q does not parse", vm.IP)
	}
	if vm.CreatedAt.IsZero() {
		t.Errorf("created_at is zero")
	}

	ctx := testCtx(t, time.Minute)

	// The VM is ready: health must answer (GET with body, HEAD without).
	h, err := c.GetAgentHealth(ctx, vm.Hostname, true)
	if err != nil {
		t.Fatalf("GetAgentHealth GET: %v", err)
	}
	if h.AgentUptime <= 0 && h.SystemUptime <= 0 {
		t.Errorf("health reports no uptime: %+v", h)
	}
	if _, err := c.GetAgentHealth(ctx, vm.Hostname, false); err != nil {
		t.Fatalf("GetAgentHealth HEAD: %v", err)
	}

	// Tag filters on both list endpoints.
	nodes, err := c.ListVMs(ctx, slicer.ListOptions{Tag: tag})
	if err != nil {
		t.Fatalf("ListVMs(tag): %v", err)
	}
	if len(nodes) != 1 || nodes[0].Hostname != vm.Hostname {
		t.Fatalf("ListVMs(tag=%s) = %+v, want only %s", tag, nodes, vm.Hostname)
	}
	if !contains(nodes[0].Tags, tag) {
		t.Errorf("listed node tags %v missing %s", nodes[0].Tags, tag)
	}
	if nodes[0].Status != "Running" {
		t.Errorf("status = %q, want Running", nodes[0].Status)
	}
	nodes, err = c.GetHostGroupNodes(ctx, hostGroup(), slicer.ListOptions{TagPrefix: "compat-list-"})
	if err != nil {
		t.Fatalf("GetHostGroupNodes(tag_prefix): %v", err)
	}
	found := false
	for _, n := range nodes {
		found = found || n.Hostname == vm.Hostname
	}
	if !found {
		t.Errorf("GetHostGroupNodes(tag_prefix) missing %s: %+v", vm.Hostname, nodes)
	}
	nodes, err = c.ListVMs(ctx, slicer.ListOptions{Tag: "no-such-tag-" + randSuffix()})
	if err != nil {
		t.Fatalf("ListVMs(missing tag): %v", err)
	}
	if len(nodes) != 0 {
		t.Errorf("ListVMs(missing tag) = %+v, want empty", nodes)
	}

	// Describe.
	d, err := c.DescribeVM(ctx, vm.Hostname)
	if err != nil {
		t.Fatalf("DescribeVM: %v", err)
	}
	if d.Hostname != vm.Hostname || d.Status != "Running" {
		t.Errorf("DescribeVM = hostname %q status %q", d.Hostname, d.Status)
	}
	if d.CPUs != vmCPUs || d.RamBytes != vmRAM {
		t.Errorf("DescribeVM cpus=%d ram=%d, want %d/%d", d.CPUs, d.RamBytes, vmCPUs, vmRAM)
	}
	if d.BgExecs == nil {
		t.Errorf("DescribeVM bg_execs omitted for a running agent; want []")
	}

	// Unknown VM.
	if _, err := c.DescribeVM(ctx, hostGroup()+"-999999"); err == nil {
		t.Errorf("DescribeVM(unknown) succeeded")
	}

	// Delete with force.
	res, err := c.DeleteVMWithOptions(ctx, hostGroup(), vm.Hostname, &slicer.SlicerDeleteOptions{Force: true})
	if err != nil {
		t.Fatalf("DeleteVMWithOptions(force): %v", err)
	}
	if res.Error != "" {
		t.Errorf("delete response error: %q", res.Error)
	}
	nodes, err = c.ListVMs(ctx, slicer.ListOptions{Tag: tag})
	if err != nil {
		t.Fatalf("ListVMs after delete: %v", err)
	}
	if len(nodes) != 0 {
		t.Errorf("VM still listed after delete: %+v", nodes)
	}
}

func TestCreateRejectsDiskImage(t *testing.T) {
	requireDaemon(t)
	c := newClient(nil)
	vm, err := c.CreateVM(testCtx(t, 30*time.Second), hostGroup(), slicer.SlicerCreateNodeRequest{
		CPUs: vmCPUs, RamBytes: vmRAM, DiskImage: "/tmp/nope.img", Tags: []string{vmTag},
	})
	if err == nil {
		deleteVM(t, c, vm.Hostname)
	}
	if !slicer.IsAPIStatus(err, http.StatusBadRequest) {
		t.Fatalf("create with disk_image: err = %v, want 400", err)
	}
}

func TestCreateRejectsOverLimit(t *testing.T) {
	requireDaemon(t)
	c := newClient(nil)
	ctx := testCtx(t, 30*time.Second)
	groups, err := c.GetHostGroups(ctx)
	if err != nil {
		t.Fatalf("GetHostGroups: %v", err)
	}
	for _, g := range groups {
		if g.Name != hostGroup() || g.CPUs == 0 {
			continue
		}
		vm, err := c.CreateVM(ctx, hostGroup(), slicer.SlicerCreateNodeRequest{CPUs: g.CPUs + 1, Tags: []string{vmTag}})
		if err == nil {
			deleteVM(t, c, vm.Hostname)
		}
		if !slicer.IsAPIStatus(err, http.StatusBadRequest) {
			t.Fatalf("create with cpus=%d over limit %d: err = %v, want 400", g.CPUs+1, g.CPUs, err)
		}
		return
	}
	t.Skip("host group reports no cpu limit")
}

func TestLogsAndStats(t *testing.T) {
	host := sharedVM(t)
	c := newClient(nil)
	ctx := testCtx(t, time.Minute)

	logs, err := c.GetVMLogs(ctx, host, 5)
	if err != nil {
		t.Fatalf("GetVMLogs: %v", err)
	}
	if logs.Hostname != host {
		t.Errorf("logs hostname = %q, want %q", logs.Hostname, host)
	}
	if n := strings.Count(strings.TrimRight(logs.Content, "\n"), "\n") + 1; logs.Content != "" && n > 5 {
		t.Errorf("lines=5 returned %d lines", n)
	}
	all, err := c.GetVMLogs(ctx, host, 0)
	if err != nil {
		t.Fatalf("GetVMLogs(0): %v", err)
	}
	if all.Content == "" && realGuest() {
		t.Errorf("full serial log is empty")
	}
	if len(all.Content) < len(logs.Content) {
		t.Errorf("lines=0 (%d bytes) shorter than lines=5 (%d bytes)", len(all.Content), len(logs.Content))
	}

	stats, err := c.GetVMStats(ctx, "")
	if err != nil {
		t.Fatalf("GetVMStats(all): %v", err)
	}
	if stats == nil {
		t.Fatalf("GetVMStats(all) returned null, want array")
	}
	one, err := c.GetVMStats(ctx, host)
	if err != nil {
		t.Fatalf("GetVMStats(%s): %v", host, err)
	}
	if len(one) != 1 || one[0].Hostname != host {
		t.Fatalf("GetVMStats(%s) = %+v, want one entry", host, one)
	}
	if one[0].Error == "" {
		s := one[0].Snapshot
		if s == nil {
			t.Fatalf("stats snapshot is null without an error")
		}
		if s.TotalCPUS != vmCPUs && realGuest() {
			t.Errorf("snapshot totalCpus = %d, want %d", s.TotalCPUS, vmCPUs)
		}
		if s.TotalMemory == 0 || s.DiskSpaceTotal == 0 {
			t.Errorf("snapshot memory/disk totals are zero: %+v", *s)
		}
	}
}
