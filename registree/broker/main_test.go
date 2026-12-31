package main

import (
	"bufio"
	"encoding/json"
	"net"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestJournalReplayAndChain(t *testing.T) {
	path := filepath.Join(t.TempDir(), "j.jsonl")
	j, err := OpenJournal(path, "mikal")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := j.Append("hello", "phone", map[string]string{"role": "phone"}); err != nil {
		t.Fatal(err)
	}
	if _, err := j.Append("profile_delta", "phone", map[string]string{"theme": "olive"}); err != nil {
		t.Fatal(err)
	}
	if _, err := j.Append("window_created", "guest", map[string]string{"window": "w1", "class": "Notepad"}); err != nil {
		t.Fatal(err)
	}

	j2, err := OpenJournal(path, "mikal")
	if err != nil {
		t.Fatal(err)
	}
	st := j2.State()
	if st.Seq != 3 || st.Profile["theme"] != "olive" || st.Windows["w1"]["class"] != "Notepad" {
		t.Fatalf("replay state wrong: %+v", st)
	}
	if _, ok := st.Seats["phone"]; !ok {
		t.Fatalf("seat missing after replay: %+v", st.Seats)
	}

	// Tamper: flip a byte in the file, replay must refuse.
	data, _ := os.ReadFile(path)
	data[len(data)/2] ^= 0x01
	os.WriteFile(path, data, 0o600)
	if _, err := OpenJournal(path, "mikal"); err == nil {
		t.Fatal("tampered journal replayed without error")
	}
}

func TestTokens(t *testing.T) {
	tok, err := NewTokens()
	if err != nil {
		t.Fatal(err)
	}
	good := tok.Issue("notepad.exe", "mikal", time.Minute)
	if !tok.Verify(good) {
		t.Fatal("fresh token rejected")
	}
	if tok.Verify(good + "00") {
		t.Fatal("forged token accepted")
	}
	expired := tok.Issue("notepad.exe", "mikal", -time.Minute)
	if tok.Verify(expired) {
		t.Fatal("expired token accepted")
	}
}

type client struct {
	conn net.Conn
	sc   *bufio.Scanner
}

func dial(t *testing.T, addr string) *client {
	t.Helper()
	conn, err := net.Dial("tcp", addr)
	if err != nil {
		t.Fatal(err)
	}
	sc := bufio.NewScanner(conn)
	sc.Buffer(make([]byte, 0, 64*1024), 1024*1024)
	return &client{conn, sc}
}

func (c *client) send(t *testing.T, f Frame) {
	t.Helper()
	line, _ := json.Marshal(f)
	if _, err := c.conn.Write(append(line, '\n')); err != nil {
		t.Fatal(err)
	}
}

func (c *client) recv(t *testing.T) Frame {
	t.Helper()
	c.conn.SetReadDeadline(time.Now().Add(5 * time.Second))
	if !c.sc.Scan() {
		t.Fatalf("no frame: %v", c.sc.Err())
	}
	var f Frame
	if err := json.Unmarshal(c.sc.Bytes(), &f); err != nil {
		t.Fatal(err)
	}
	return f
}

// The core Registree move: CreateWindowEx is held by the broker until the
// NT answerer replies. No answerer, no window.
func TestWindowCreateHeldUntilAnswer(t *testing.T) {
	path := filepath.Join(t.TempDir(), "j.jsonl")
	j, _ := OpenJournal(path, "mikal")
	tok, _ := NewTokens()
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer ln.Close()
	go NewBroker(j, tok).Serve(ln)
	addr := ln.Addr().String()

	host := dial(t, addr)
	host.send(t, Frame{Type: "hello", ID: "h1", Role: "host", Seat: "fedora"})
	if f := host.recv(t); f.Type != "welcome" || !f.OK {
		t.Fatalf("host welcome: %+v", f)
	}

	// No answerer yet: request must fail honestly, not fake a window.
	host.send(t, Frame{Type: "window_create_request", ID: "r0", Window: "w0", Class: "Notepad"})
	if f := host.recv(t); f.OK || f.Error == "" {
		t.Fatalf("window created without answerer: %+v", f)
	}

	guest := dial(t, addr)
	guest.send(t, Frame{Type: "hello", ID: "g1", Role: "nt-answerer", Seat: "libernt"})
	guest.recv(t) // welcome

	host.send(t, Frame{Type: "window_create_request", ID: "r1", Window: "w1", Class: "Notepad", Title: "Untitled", App: "notepad.exe"})
	asked := guest.recv(t)
	if asked.Type != "window_create_request" || asked.Window != "w1" {
		t.Fatalf("answerer did not receive held request: %+v", asked)
	}
	guest.send(t, Frame{Type: "window_create_answer", ID: "r1", Window: "w1", Class: "Notepad", OK: true,
		Fields: map[string]string{"session": "1", "style": "0xCF0000"}})
	ans := host.recv(t)
	if !ans.OK || ans.Window != "w1" {
		t.Fatalf("host answer: %+v", ans)
	}

	host.send(t, Frame{Type: "launch_request", ID: "l1", App: "notepad.exe"})
	lt := host.recv(t)
	if lt.Token == "" || !tok.Verify(lt.Token) {
		t.Fatalf("launch token bad: %+v", lt)
	}

	host.send(t, Frame{Type: "state_query", ID: "s1"})
	st := host.recv(t)
	if st.State == nil || st.State.Windows["w1"]["style"] != "0xCF0000" {
		t.Fatalf("state missing window: %+v", st.State)
	}
	if _, ok := st.State.Seats["fedora"]; !ok {
		t.Fatalf("state missing fedora seat: %+v", st.State.Seats)
	}
}
