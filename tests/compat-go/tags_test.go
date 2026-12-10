package compat

import (
	"net/http"
	"sort"
	"strings"
	"testing"
	"time"

	slicer "github.com/slicervm/sdk"
)

func sortedTags(tags []string) string {
	s := append([]string(nil), tags...)
	sort.Strings(s)
	return strings.Join(s, ",")
}

func TestTags(t *testing.T) {
	requireDaemon(t)
	c := newClient(nil)
	vm := createVM(t, c, slicer.SlicerCreateNodeRequest{Tags: []string{"t-initial"}})
	ctx := testCtx(t, time.Minute)
	h := vm.Hostname

	tags, err := c.GetVMTags(ctx, h)
	if err != nil {
		t.Fatalf("GetVMTags: %v", err)
	}
	if tags.Hostname != h || sortedTags(tags.Tags) != sortedTags([]string{"t-initial", vmTag}) {
		t.Fatalf("GetVMTags = %+v", tags)
	}

	if tags, err = c.AddVMTags(ctx, h, "t-a", "t-b"); err != nil {
		t.Fatalf("AddVMTags: %v", err)
	}
	if !contains(tags.Tags, "t-a") || !contains(tags.Tags, "t-b") || !contains(tags.Tags, "t-initial") {
		t.Errorf("after add: %v", tags.Tags)
	}
	if tags, err = c.RemoveVMTags(ctx, h, "t-a"); err != nil {
		t.Fatalf("RemoveVMTags: %v", err)
	}
	if contains(tags.Tags, "t-a") || !contains(tags.Tags, "t-b") {
		t.Errorf("after remove: %v", tags.Tags)
	}

	// name= tag: set, look up by tag, rename, survive replace, clear.
	name := "compat-" + randSuffix()
	if tags, err = c.SetVMName(ctx, h, name); err != nil {
		t.Fatalf("SetVMName: %v", err)
	}
	if !contains(tags.Tags, "name="+name) {
		t.Errorf("after SetVMName: %v", tags.Tags)
	}
	nodes, err := c.ListVMs(ctx, slicer.ListOptions{Tag: "name=" + name})
	if err != nil {
		t.Fatalf("ListVMs(tag=name=…): %v", err)
	}
	if len(nodes) != 1 || nodes[0].Hostname != h {
		t.Errorf("ListVMs(tag=name=%s) = %+v", name, nodes)
	}
	renamed := name + "-2"
	if tags, err = c.SetVMName(ctx, h, renamed); err != nil {
		t.Fatalf("SetVMName(rename): %v", err)
	}
	n := 0
	for _, tag := range tags.Tags {
		if strings.HasPrefix(tag, "name=") {
			n++
		}
	}
	if n != 1 || !contains(tags.Tags, "name="+renamed) {
		t.Errorf("after rename: %v (want exactly one name= tag)", tags.Tags)
	}

	if tags, err = c.ReplaceVMTags(ctx, h, "r-1", "r-2"); err != nil {
		t.Fatalf("ReplaceVMTags: %v", err)
	}
	if sortedTags(tags.Tags) != sortedTags([]string{"r-1", "r-2", "name=" + renamed}) {
		t.Errorf("after replace: %v (name= tag must be kept)", tags.Tags)
	}

	if tags, err = c.ClearVMName(ctx, h); err != nil {
		t.Fatalf("ClearVMName: %v", err)
	}
	if sortedTags(tags.Tags) != "r-1,r-2" {
		t.Errorf("after ClearVMName: %v", tags.Tags)
	}

	// Combined add+name in one update.
	newName := "combo-" + randSuffix()
	if tags, err = c.UpdateVMTags(ctx, h, slicer.SlicerVMTagUpdate{Add: []string{"c-1"}, Remove: []string{"r-1"}, Name: &newName}); err != nil {
		t.Fatalf("UpdateVMTags(add+remove+name): %v", err)
	}
	if sortedTags(tags.Tags) != sortedTags([]string{"r-2", "c-1", "name=" + newName}) {
		t.Errorf("after combined update: %v", tags.Tags)
	}

	// replace with add is rejected and changes nothing.
	empty := []string{}
	_, err = c.UpdateVMTags(ctx, h, slicer.SlicerVMTagUpdate{Add: []string{"bad"}, Replace: &empty})
	if !slicer.IsAPIStatus(err, http.StatusBadRequest) {
		t.Errorf("replace+add: err = %v, want 400", err)
	}
	if tags, err = c.GetVMTags(ctx, h); err != nil || contains(tags.Tags, "bad") {
		t.Errorf("rejected update changed tags: %v (%v)", tags, err)
	}

	// Tags show up in node listings.
	nodes, err = c.ListVMs(ctx, slicer.ListOptions{Tag: "c-1"})
	if err != nil || len(nodes) != 1 || !contains(nodes[0].Tags, "name="+newName) {
		t.Errorf("ListVMs(tag=c-1) = %+v, %v", nodes, err)
	}
}
