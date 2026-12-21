// Package main is SeeMyMac's built-in Tailscale node for the iPhone, built as a C archive
// (go build -buildmode=c-archive) and linked into the app.
//
// The phone joins the tailnet as its own machine with tsnet, in userspace: no VPN profile, so it
// works whether or not another VPN is on. The Rust core cannot use tsnet's connections directly, so
// each one is relayed through a socket on 127.0.0.1:
//
//   - TCP: smm_ts_dial_tcp dials the peer on the tailnet, then listens on a loopback port for the
//     one connection the core makes to it and copies bytes both ways.
//   - UDP: smm_ts_udp_relay listens on the node's tailnet address, on the port Apple High
//     Performance uses, and passes each datagram unchanged to and from a loopback socket.
//
// Every function is safe to call from any thread. Strings returned to C are malloc'd and must be
// freed with smm_ts_free.
package main

/*
#include <stdlib.h>
*/
import "C"

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/netip"
	"os"
	"strings"
	"sync"
	"time"
	"unsafe"

	"tailscale.com/ipn"
	"tailscale.com/ipn/ipnstate"
	"tailscale.com/tsnet"
)

var (
	mu      sync.Mutex
	srv     *tsnet.Server
	lastErr string
	relays  = map[int]*udpRelay{} // by loopback port
)

func main() {} // required by -buildmode=c-archive; never runs

func setErr(err error) C.int {
	mu.Lock()
	lastErr = err.Error()
	mu.Unlock()
	return -1
}

func server() (*tsnet.Server, error) {
	mu.Lock()
	defer mu.Unlock()
	if srv == nil {
		return nil, errors.New("Tailscale is not started")
	}
	return srv, nil
}

//export smm_ts_free
func smm_ts_free(p *C.char) { C.free(unsafe.Pointer(p)) }

//export smm_ts_last_error
func smm_ts_last_error() *C.char {
	mu.Lock()
	defer mu.Unlock()
	return C.CString(lastErr)
}

// smm_ts_start starts the node, keeping its state (keys, login) in dir. A node that has never
// signed in asks the control server for a login link, which smm_ts_state then reports. An empty
// control_url means Tailscale's own. Starting again while running does nothing.
//
//export smm_ts_start
func smm_ts_start(dir, hostname, controlURL *C.char) C.int {
	mu.Lock()
	if srv != nil {
		mu.Unlock()
		return 0
	}
	s := &tsnet.Server{
		Dir:        C.GoString(dir),
		Hostname:   C.GoString(hostname),
		ControlURL: C.GoString(controlURL),
		Logf:       func(string, ...any) {}, // tsnet's own logging is very chatty
		UserLogf:   func(string, ...any) {},
	}
	srv = s
	mu.Unlock()
	if err := s.Start(); err != nil {
		mu.Lock()
		srv = nil
		mu.Unlock()
		s.Close()
		return setErr(err)
	}
	return 0
}

// smm_ts_stop shuts the node down; it keeps its login for the next start.
//
//export smm_ts_stop
func smm_ts_stop() {
	mu.Lock()
	s := srv
	srv = nil
	rs := relays
	relays = map[int]*udpRelay{}
	mu.Unlock()
	for _, r := range rs {
		r.close()
	}
	if s != nil {
		s.Close()
	}
}

// smm_ts_logout signs the node out of the tailnet (removing it) and stops it.
//
//export smm_ts_logout
func smm_ts_logout() C.int {
	s, err := server()
	if err != nil {
		return setErr(err)
	}
	lc, err := s.LocalClient()
	if err != nil {
		return setErr(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if err := lc.Logout(ctx); err != nil {
		return setErr(err)
	}
	smm_ts_stop()
	return 0
}

// smm_ts_rename changes the node's name in the tailnet.
//
//export smm_ts_rename
func smm_ts_rename(hostname *C.char) C.int {
	s, err := server()
	if err != nil {
		return setErr(err)
	}
	lc, err := s.LocalClient()
	if err != nil {
		return setErr(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	_, err = lc.EditPrefs(ctx, &ipn.MaskedPrefs{Prefs: ipn.Prefs{Hostname: C.GoString(hostname)}, HostnameSet: true})
	if err != nil {
		return setErr(err)
	}
	return 0
}

// The node's state, as smm_ts_state reports it.
type state struct {
	State   string   `json:"state"` // "Stopped", "Starting", "NeedsLogin", "NeedsMachineAuth", "Running"
	AuthURL string   `json:"authURL,omitempty"`
	Name    string   `json:"name,omitempty"` // MagicDNS name, without the trailing dot
	IPs     []string `json:"ips,omitempty"`
	Tailnet string   `json:"tailnet,omitempty"`
}

func status(withPeers bool) (*ipnstate.Status, error) {
	s, err := server()
	if err != nil {
		return nil, err
	}
	lc, err := s.LocalClient()
	if err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if withPeers {
		return lc.Status(ctx)
	}
	return lc.StatusWithoutPeers(ctx)
}

// smm_ts_state returns the node's state as JSON (see type state).
//
//export smm_ts_state
func smm_ts_state() *C.char {
	out := state{State: "Stopped"}
	if st, err := status(false); err == nil {
		out.State = st.BackendState
		out.AuthURL = st.AuthURL
		if st.Self != nil {
			out.Name = strings.TrimSuffix(st.Self.DNSName, ".")
		}
		for _, ip := range st.TailscaleIPs {
			out.IPs = append(out.IPs, ip.String())
		}
		if st.CurrentTailnet != nil {
			out.Tailnet = st.CurrentTailnet.Name
		}
	}
	b, _ := json.Marshal(out)
	return C.CString(string(b))
}

// smm_ts_status returns the full status JSON, as `tailscale status --json` prints it, or NULL.
//
//export smm_ts_status
func smm_ts_status() *C.char {
	st, err := status(true)
	if err != nil {
		setErr(err)
		return nil
	}
	b, _ := json.Marshal(st)
	return C.CString(string(b))
}

// smm_ts_resolve returns the tailnet IPv4 address of the online peer that host names, or NULL.
// host may be a tailnet IP, a MagicDNS name (with or without the tailnet suffix) or a peer's host
// name, compared without case. It is always NULL while the Tailscale app's VPN is connected: the
// system then reaches the tailnet itself, and a session should not take two paths to it.
//
//export smm_ts_resolve
func smm_ts_resolve(host *C.char) *C.char {
	if ip := resolve(C.GoString(host)); ip.IsValid() {
		return C.CString(ip.String())
	}
	return nil
}

func resolve(host string) netip.Addr {
	host = strings.ToLower(strings.TrimSuffix(strings.TrimSpace(host), "."))
	if host == "" || systemTailscale() {
		return netip.Addr{}
	}
	st, err := status(true)
	if err != nil {
		return netip.Addr{}
	}
	return pick(st, host)
}

// pick finds host among the status's peers and returns the peer's IPv4 address (or its first
// address when it has no IPv4).
func pick(st *ipnstate.Status, host string) netip.Addr {
	want, err := netip.ParseAddr(host)
	isIP := err == nil
	for _, p := range st.Peer {
		if len(p.TailscaleIPs) == 0 {
			continue
		}
		dns := strings.ToLower(strings.TrimSuffix(p.DNSName, "."))
		short, _, _ := strings.Cut(dns, ".")
		match := dns == host || (short != "" && short == host) || strings.EqualFold(p.HostName, host)
		for _, ip := range p.TailscaleIPs {
			match = match || (isIP && ip == want)
		}
		if !match {
			continue
		}
		for _, ip := range p.TailscaleIPs {
			if ip.Is4() {
				return ip
			}
		}
		return p.TailscaleIPs[0]
	}
	return netip.Addr{}
}

// smm_ts_dial_tcp connects to host:port over the tailnet and returns a loopback port on 127.0.0.1
// that the caller must connect to within ten seconds; that one connection carries the stream.
//
//export smm_ts_dial_tcp
func smm_ts_dial_tcp(host *C.char, port C.int, timeoutMs C.int) C.int {
	s, err := server()
	if err != nil {
		return setErr(err)
	}
	h := C.GoString(host)
	target := h
	if ip := resolve(h); ip.IsValid() {
		target = ip.String()
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Duration(timeoutMs)*time.Millisecond)
	defer cancel()
	remote, err := s.Dial(ctx, "tcp", net.JoinHostPort(target, fmt.Sprint(int(port))))
	if err != nil {
		return setErr(fmt.Errorf("cannot reach %s over Tailscale: %w", h, err))
	}
	ln, err := net.ListenTCP("tcp4", &net.TCPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if err != nil {
		remote.Close()
		return setErr(err)
	}
	go func() {
		defer ln.Close()
		ln.SetDeadline(time.Now().Add(10 * time.Second))
		local, err := ln.AcceptTCP()
		if err != nil {
			remote.Close()
			return
		}
		local.SetNoDelay(true)
		pipe(local, remote)
	}()
	return C.int(ln.Addr().(*net.TCPAddr).Port)
}

// pipe copies both ways until either side closes, then closes both.
func pipe(a, b net.Conn) {
	var once sync.Once
	done := func() { once.Do(func() { a.Close(); b.Close() }) }
	go func() { io.Copy(a, b); done() }()
	io.Copy(b, a)
	done()
}

// A UDP relay between the tailnet and a loopback socket.
type udpRelay struct {
	tail  net.PacketConn // on the node's tailnet address
	local *net.UDPConn   // on 127.0.0.1
	peer  net.Addr       // where datagrams from the core go on the tailnet
	mu    sync.Mutex
	app   *net.UDPAddr // the core's socket, learnt from the first datagram it sends
}

func (r *udpRelay) close() {
	r.tail.Close()
	r.local.Close()
}

// smm_ts_udp_relay listens on the node's tailnet IPv4 address at tail_port and relays datagrams to
// and from peer:peer_port. It returns the loopback port the core sends to and receives from; the
// core's own socket is learnt from the first datagram it sends.
//
//export smm_ts_udp_relay
func smm_ts_udp_relay(tailPort C.int, peer *C.char, peerPort C.int) C.int {
	s, err := server()
	if err != nil {
		return setErr(err)
	}
	ip4, _ := s.TailscaleIPs()
	if !ip4.IsValid() {
		return setErr(errors.New("Tailscale has no IPv4 address yet"))
	}
	peerIP := resolve(C.GoString(peer))
	if !peerIP.IsValid() {
		if peerIP, err = netip.ParseAddr(C.GoString(peer)); err != nil {
			return setErr(fmt.Errorf("%s is not on the tailnet", C.GoString(peer)))
		}
	}
	tail, err := s.ListenPacket("udp4", netip.AddrPortFrom(ip4, uint16(tailPort)).String())
	if err != nil {
		return setErr(err)
	}
	local, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if err != nil {
		tail.Close()
		return setErr(err)
	}
	local.SetReadBuffer(8 << 20)
	r := &udpRelay{tail: tail, local: local, peer: net.UDPAddrFromAddrPort(netip.AddrPortFrom(peerIP, uint16(peerPort)))}
	port := local.LocalAddr().(*net.UDPAddr).Port
	mu.Lock()
	relays[port] = r
	mu.Unlock()
	go r.fromApp()
	go r.fromTailnet()
	return C.int(port)
}

func (r *udpRelay) fromApp() {
	buf := make([]byte, 65536)
	for {
		n, from, err := r.local.ReadFromUDP(buf)
		if err != nil {
			return
		}
		r.mu.Lock()
		r.app = from
		r.mu.Unlock()
		r.tail.WriteTo(buf[:n], r.peer)
	}
}

func (r *udpRelay) fromTailnet() {
	buf := make([]byte, 65536)
	for {
		n, _, err := r.tail.ReadFrom(buf)
		if err != nil {
			return
		}
		r.mu.Lock()
		app := r.app
		r.mu.Unlock()
		if app != nil {
			r.local.WriteToUDP(buf[:n], app)
		}
	}
}

// smm_ts_udp_close stops the relay smm_ts_udp_relay returned port for.
//
//export smm_ts_udp_close
func smm_ts_udp_close(port C.int) {
	mu.Lock()
	r := relays[int(port)]
	delete(relays, int(port))
	mu.Unlock()
	if r != nil {
		r.close()
	}
}

// systemTailscale reports whether the device has a Tailscale VPN of its own (the Tailscale app):
// an interface holds an address in Tailscale's IPv6 range. The built-in node's addresses live only
// in its userspace network stack, never on an interface. SEEMYMAC_TS_IGNORE_VPN=1 skips the check
// (for testing in the simulator, which shares the Mac's interfaces).
func systemTailscale() bool {
	if os.Getenv("SEEMYMAC_TS_IGNORE_VPN") == "1" {
		return false
	}
	prefix := netip.MustParsePrefix("fd7a:115c:a1e0::/48")
	addrs, err := net.InterfaceAddrs()
	if err != nil {
		return false
	}
	for _, a := range addrs {
		if n, ok := a.(*net.IPNet); ok {
			if ip, ok := netip.AddrFromSlice(n.IP); ok && prefix.Contains(ip.Unmap()) {
				return true
			}
		}
	}
	return false
}

// smm_ts_system_active returns 1 while the Tailscale app's VPN is connected, else 0.
//
//export smm_ts_system_active
func smm_ts_system_active() C.int {
	if systemTailscale() {
		return 1
	}
	return 0
}

// A peer that could be running a remote-desktop server, as smm_ts_peers lists it.
type peer struct {
	Name string `json:"name"` // the name its owner gave it
	Host string `json:"host"` // MagicDNS name, without the trailing dot
	IP   string `json:"ip"`   // tailnet IPv4 (or IPv6 when it has none)
	OS   string `json:"os"`
}

// peers lists the online peers, leaving out phones and tablets, which do not serve desktops.
func peers(st *ipnstate.Status) []peer {
	out := []peer{}
	for _, p := range st.Peer {
		if !p.Online || len(p.TailscaleIPs) == 0 || p.OS == "iOS" || p.OS == "android" {
			continue
		}
		host := strings.TrimSuffix(p.DNSName, ".")
		ip := p.TailscaleIPs[0]
		for _, a := range p.TailscaleIPs {
			if a.Is4() {
				ip = a
			}
		}
		name := p.HostName
		if name == "" || name == "localhost" {
			name, _, _ = strings.Cut(host, ".")
		}
		if name == "" {
			name = ip.String()
		}
		if host == "" {
			host = ip.String()
		}
		out = append(out, peer{Name: name, Host: host, IP: ip.String(), OS: p.OS})
	}
	return out
}

// smm_ts_peers returns the online peers as a JSON array (see type peer), or NULL.
//
//export smm_ts_peers
func smm_ts_peers() *C.char {
	st, err := status(true)
	if err != nil {
		setErr(err)
		return nil
	}
	b, _ := json.Marshal(peers(st))
	return C.CString(string(b))
}

// smm_ts_probe returns 0 when host:port accepts a TCP connection over the tailnet within
// timeout_ms, else -1.
//
//export smm_ts_probe
func smm_ts_probe(host *C.char, port C.int, timeoutMs C.int) C.int {
	s, err := server()
	if err != nil {
		return setErr(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Duration(timeoutMs)*time.Millisecond)
	defer cancel()
	c, err := s.Dial(ctx, "tcp", net.JoinHostPort(C.GoString(host), fmt.Sprint(int(port))))
	if err != nil {
		return setErr(err)
	}
	c.Close()
	return 0
}
