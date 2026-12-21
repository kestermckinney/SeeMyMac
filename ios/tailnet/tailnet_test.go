package main

import (
	"net/netip"
	"testing"

	"tailscale.com/ipn/ipnstate"
	"tailscale.com/types/key"
)

func TestPickFindsPeersByNameOrAddress(t *testing.T) {
	st := &ipnstate.Status{Peer: map[key.NodePublic]*ipnstate.PeerStatus{
		key.NewNode().Public(): {HostName: "Paul's iMac", DNSName: "pauls-imac.tail1.ts.net.", TailscaleIPs: []netip.Addr{netip.MustParseAddr("fd7a:115c:a1e0::1"), netip.MustParseAddr("100.108.34.100")}},
		key.NewNode().Public(): {HostName: "pauls-winvm", DNSName: "pauls-winvm.tail1.ts.net.", TailscaleIPs: []netip.Addr{netip.MustParseAddr("100.98.42.62")}},
	}}
	for host, want := range map[string]string{
		"pauls-imac":              "100.108.34.100",
		"pauls-imac.tail1.ts.net": "100.108.34.100",
		"paul's imac":             "100.108.34.100",
		"fd7a:115c:a1e0::1":       "100.108.34.100",
		"100.98.42.62":            "100.98.42.62",
		"pauls-winvm":             "100.98.42.62",
		"pauls-imac.local":        "invalid IP",
		"192.168.1.126":           "invalid IP",
	} {
		if got := pick(st, host).String(); got != want {
			t.Errorf("pick(%q) = %s, want %s", host, got, want)
		}
	}
}

func TestPeersLeavesOutPhonesAndOfflineComputers(t *testing.T) {
	st := &ipnstate.Status{Peer: map[key.NodePublic]*ipnstate.PeerStatus{
		key.NewNode().Public(): {HostName: "Paul's iMac", DNSName: "pauls-imac.tail1.ts.net.", OS: "macOS", Online: true, TailscaleIPs: []netip.Addr{netip.MustParseAddr("100.108.34.100"), netip.MustParseAddr("fd7a:115c:a1e0::1")}},
		key.NewNode().Public(): {HostName: "pauls-hp", DNSName: "pauls-hp.tail1.ts.net.", OS: "linux", Online: false, TailscaleIPs: []netip.Addr{netip.MustParseAddr("100.98.146.65")}},
		key.NewNode().Public(): {HostName: "pauls-iphone", DNSName: "pauls-iphone.tail1.ts.net.", OS: "iOS", Online: true, TailscaleIPs: []netip.Addr{netip.MustParseAddr("100.114.112.19")}},
		key.NewNode().Public(): {HostName: "localhost", DNSName: "den-pc.tail1.ts.net.", OS: "windows", Online: true, TailscaleIPs: []netip.Addr{netip.MustParseAddr("100.98.42.62")}},
	}}
	got := map[string]peer{}
	for _, p := range peers(st) {
		got[p.Name] = p
	}
	if len(got) != 2 {
		t.Fatalf("got %d peers, want 2: %v", len(got), got)
	}
	if p := got["Paul's iMac"]; p.Host != "pauls-imac.tail1.ts.net" || p.IP != "100.108.34.100" {
		t.Errorf("iMac = %+v", p)
	}
	if p := got["den-pc"]; p.IP != "100.98.42.62" || p.OS != "windows" {
		t.Errorf("den-pc = %+v", p)
	}
}
