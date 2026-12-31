// Registree Heart broker: the always-alive user.
//
// One Go process owns session truth: a hash-chained journal of tiny state
// records, the session registry, launch tokens, and window-create requests
// held open until an NT answerer replies. Bulk data (disks, hives, pixels)
// never enters this process; only pointers, hashes, and deltas do.
package main

import (
	"bufio"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"flag"
	"fmt"
	"log"
	"net"
	"os"
	"path/filepath"
	"sort"
	"sync"
	"time"
)

// Frame is one JSON line on the wire. Every seat speaks frames.
type Frame struct {
	Type    string            `json:"type"`
	ID      string            `json:"id,omitempty"`
	Role    string            `json:"role,omitempty"`
	Seat    string            `json:"seat,omitempty"`
	Session string            `json:"session,omitempty"`
	Window  string            `json:"window,omitempty"`
	App     string            `json:"app,omitempty"`
	Class   string            `json:"class,omitempty"`
	Title   string            `json:"title,omitempty"`
	Token   string            `json:"token,omitempty"`
	OK      bool              `json:"ok,omitempty"`
	Error   string            `json:"error,omitempty"`
	Fields  map[string]string `json:"fields,omitempty"`
	State   *State            `json:"state,omitempty"`
}

// Entry is one journal record. Hash chains to the previous entry so a
// missing or altered record breaks verification on replay.
type Entry struct {
	Seq     uint64            `json:"seq"`
	Time    int64             `json:"time"`
	Kind    string            `json:"kind"`
	Session string            `json:"session,omitempty"`
	Seat    string            `json:"seat,omitempty"`
	Fields  map[string]string `json:"fields,omitempty"`
	Prev    string            `json:"prev"`
	Hash    string            `json:"hash"`
}

// State is the replayed truth: who the user is, which seats are alive,
// which windows exist, and the profile deltas applied so far.
type State struct {
	Session string                       `json:"session"`
	Seats   map[string]int64             `json:"seats"`   // seat -> last heartbeat unix
	Windows map[string]map[string]string `json:"windows"` // window id -> fields
	Profile map[string]string            `json:"profile"`
	Head    string                       `json:"head"`
	Seq     uint64                       `json:"seq"`
}

func newState(session string) *State {
	return &State{
		Session: session,
		Seats:   map[string]int64{},
		Windows: map[string]map[string]string{},
		Profile: map[string]string{},
	}
}

func (s *State) apply(e Entry) {
	switch e.Kind {
	case "heartbeat", "hello":
		if e.Seat != "" {
			s.Seats[e.Seat] = e.Time
		}
	case "profile_delta":
		for k, v := range e.Fields {
			s.Profile[k] = v
		}
	case "window_created":
		id := e.Fields["window"]
		if id != "" {
			w := map[string]string{}
			for k, v := range e.Fields {
				w[k] = v
			}
			s.Windows[id] = w
		}
	case "window_closed":
		delete(s.Windows, e.Fields["window"])
	}
	s.Head = e.Hash
	s.Seq = e.Seq
}

// Journal is an append-only hash-chained record file.
type Journal struct {
	mu    sync.Mutex
	path  string
	state *State
}

func entryHash(e Entry) string {
	keys := make([]string, 0, len(e.Fields))
	for k := range e.Fields {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	h := sha256.New()
	fmt.Fprintf(h, "%d|%d|%s|%s|%s|%s", e.Seq, e.Time, e.Kind, e.Session, e.Seat, e.Prev)
	for _, k := range keys {
		fmt.Fprintf(h, "|%s=%s", k, e.Fields[k])
	}
	return hex.EncodeToString(h.Sum(nil))
}

// OpenJournal replays and verifies an existing journal, or starts a new one.
func OpenJournal(path, session string) (*Journal, error) {
	j := &Journal{path: path, state: newState(session)}
	f, err := os.Open(path)
	if os.IsNotExist(err) {
		return j, nil
	}
	if err != nil {
		return nil, err
	}
	defer f.Close()
	sc := bufio.NewScanner(f)
	sc.Buffer(make([]byte, 0, 64*1024), 1024*1024)
	prev := ""
	var seq uint64
	for sc.Scan() {
		line := sc.Bytes()
		if len(line) == 0 {
			continue
		}
		var e Entry
		if err := json.Unmarshal(line, &e); err != nil {
			return nil, fmt.Errorf("journal corrupt at seq %d: %w", seq+1, err)
		}
		if e.Prev != prev {
			return nil, fmt.Errorf("journal chain broken at seq %d", e.Seq)
		}
		if entryHash(e) != e.Hash {
			return nil, fmt.Errorf("journal hash mismatch at seq %d", e.Seq)
		}
		prev = e.Hash
		seq = e.Seq
		j.state.apply(e)
	}
	return j, sc.Err()
}

// Append writes one record, fsyncs, and applies it to live state.
func (j *Journal) Append(kind, seat string, fields map[string]string) (Entry, error) {
	j.mu.Lock()
	defer j.mu.Unlock()
	e := Entry{
		Seq:     j.state.Seq + 1,
		Time:    time.Now().Unix(),
		Kind:    kind,
		Session: j.state.Session,
		Seat:    seat,
		Fields:  fields,
		Prev:    j.state.Head,
	}
	e.Hash = entryHash(e)
	line, err := json.Marshal(e)
	if err != nil {
		return e, err
	}
	if dir := filepath.Dir(j.path); dir != "." {
		if err := os.MkdirAll(dir, 0o700); err != nil {
			return e, err
		}
	}
	f, err := os.OpenFile(j.path, os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o600)
	if err != nil {
		return e, err
	}
	if _, err := f.Write(append(line, '\n')); err != nil {
		f.Close()
		return e, err
	}
	if err := f.Sync(); err != nil {
		f.Close()
		return e, err
	}
	if err := f.Close(); err != nil {
		return e, err
	}
	j.state.apply(e)
	return e, nil
}

func (j *Journal) State() State {
	j.mu.Lock()
	defer j.mu.Unlock()
	cp := *j.state
	cp.Seats = map[string]int64{}
	for k, v := range j.state.Seats {
		cp.Seats[k] = v
	}
	cp.Windows = map[string]map[string]string{}
	for k, v := range j.state.Windows {
		w := map[string]string{}
		for fk, fv := range v {
			w[fk] = fv
		}
		cp.Windows[k] = w
	}
	cp.Profile = map[string]string{}
	for k, v := range j.state.Profile {
		cp.Profile[k] = v
	}
	return cp
}

// Tokens are HMAC launch grants: app + session + expiry, signed by a key
// that never leaves the broker.
type Tokens struct{ key []byte }

func NewTokens() (*Tokens, error) {
	key := make([]byte, 32)
	if _, err := rand.Read(key); err != nil {
		return nil, err
	}
	return &Tokens{key: key}, nil
}

func (t *Tokens) Issue(app, session string, ttl time.Duration) string {
	exp := time.Now().Add(ttl).Unix()
	payload := fmt.Sprintf("%s|%s|%d", app, session, exp)
	mac := hmac.New(sha256.New, t.key)
	mac.Write([]byte(payload))
	return payload + "|" + hex.EncodeToString(mac.Sum(nil))
}

func (t *Tokens) Verify(token string) bool {
	var app, session, sig string
	var exp int64
	parts := splitN(token, "|", 4)
	if len(parts) != 4 {
		return false
	}
	app, session, sig = parts[0], parts[1], parts[3]
	if _, err := fmt.Sscan(parts[2], &exp); err != nil {
		return false
	}
	if time.Now().Unix() > exp {
		return false
	}
	mac := hmac.New(sha256.New, t.key)
	mac.Write([]byte(fmt.Sprintf("%s|%s|%d", app, session, exp)))
	want := hex.EncodeToString(mac.Sum(nil))
	return hmac.Equal([]byte(want), []byte(sig))
}

func splitN(s, sep string, n int) []string {
	var out []string
	for len(out) < n-1 {
		i := indexOf(s, sep)
		if i < 0 {
			break
		}
		out = append(out, s[:i])
		s = s[i+len(sep):]
	}
	return append(out, s)
}

func indexOf(s, sep string) int {
	for i := 0; i+len(sep) <= len(s); i++ {
		if s[i:i+len(sep)] == sep {
			return i
		}
	}
	return -1
}

// Broker routes frames between seats. Window creation is held: the host
// seat asks, the broker forwards to the NT answerer, and only the answer
// completes the request. The guest never owns the HWND.
type Broker struct {
	journal *Journal
	tokens  *Tokens
	mu      sync.Mutex
	peers   map[string]*peer // role -> peer (answerer, host, phone)
	pending map[string]*peer // request id -> waiting requester
}

type peer struct {
	conn net.Conn
	role string
	seat string
	wmu  sync.Mutex
}

func (p *peer) send(f Frame) {
	line, err := json.Marshal(f)
	if err != nil {
		return
	}
	p.wmu.Lock()
	defer p.wmu.Unlock()
	p.conn.Write(append(line, '\n'))
}

func NewBroker(j *Journal, t *Tokens) *Broker {
	return &Broker{journal: j, tokens: t, peers: map[string]*peer{}, pending: map[string]*peer{}}
}

func (b *Broker) Serve(ln net.Listener) error {
	for {
		conn, err := ln.Accept()
		if err != nil {
			return err
		}
		go b.handle(&peer{conn: conn})
	}
}

func (b *Broker) handle(p *peer) {
	defer p.conn.Close()
	sc := bufio.NewScanner(p.conn)
	sc.Buffer(make([]byte, 0, 64*1024), 1024*1024)
	for sc.Scan() {
		var f Frame
		if err := json.Unmarshal(sc.Bytes(), &f); err != nil {
			p.send(Frame{Type: "error", Error: "bad frame"})
			continue
		}
		b.route(p, f)
	}
	b.mu.Lock()
	if b.peers[p.role] == p {
		delete(b.peers, p.role)
	}
	b.mu.Unlock()
}

func (b *Broker) route(p *peer, f Frame) {
	switch f.Type {
	case "hello":
		p.role, p.seat = f.Role, f.Seat
		b.mu.Lock()
		b.peers[f.Role] = p
		b.mu.Unlock()
		b.journal.Append("hello", f.Seat, map[string]string{"role": f.Role})
		st := b.journal.State()
		p.send(Frame{Type: "welcome", ID: f.ID, OK: true, Session: st.Session, State: &st})
	case "heartbeat":
		b.journal.Append("heartbeat", p.seat, nil)
		p.send(Frame{Type: "heartbeat_ack", ID: f.ID, OK: true})
	case "profile_delta":
		b.journal.Append("profile_delta", p.seat, f.Fields)
		p.send(Frame{Type: "profile_ack", ID: f.ID, OK: true})
	case "launch_request":
		st := b.journal.State()
		tok := b.tokens.Issue(f.App, st.Session, 5*time.Minute)
		b.journal.Append("launch_granted", p.seat, map[string]string{"app": f.App})
		p.send(Frame{Type: "launch_token", ID: f.ID, OK: true, App: f.App, Token: tok})
	case "window_create_request":
		// Held open. Forward to the NT answerer; no answer, no window.
		b.mu.Lock()
		ans := b.peers["nt-answerer"]
		if ans != nil {
			b.pending[f.ID] = p
		}
		b.mu.Unlock()
		if ans == nil {
			p.send(Frame{Type: "window_create_answer", ID: f.ID, OK: false, Error: "no nt-answerer seat connected"})
			return
		}
		b.journal.Append("window_create_asked", p.seat, map[string]string{
			"window": f.Window, "class": f.Class, "title": f.Title, "app": f.App,
		})
		ans.send(f)
	case "window_create_answer":
		b.mu.Lock()
		waiter := b.pending[f.ID]
		delete(b.pending, f.ID)
		b.mu.Unlock()
		if f.OK {
			fields := map[string]string{"window": f.Window, "class": f.Class, "title": f.Title}
			for k, v := range f.Fields {
				fields[k] = v
			}
			b.journal.Append("window_created", p.seat, fields)
		}
		if waiter != nil {
			waiter.send(f)
		}
	case "window_closed":
		b.journal.Append("window_closed", p.seat, map[string]string{"window": f.Window})
		p.send(Frame{Type: "window_closed_ack", ID: f.ID, OK: true})
	case "state_query":
		st := b.journal.State()
		p.send(Frame{Type: "state", ID: f.ID, OK: true, State: &st})
	default:
		p.send(Frame{Type: "error", ID: f.ID, Error: "unknown frame type " + f.Type})
	}
}

func main() {
	addr := flag.String("addr", "127.0.0.1:47610", "listen address (loopback by default)")
	journalPath := flag.String("journal", "registree-journal.jsonl", "journal file")
	session := flag.String("session", "mikal", "session/user name")
	flag.Parse()

	j, err := OpenJournal(*journalPath, *session)
	if err != nil {
		log.Fatalf("journal: %v", err)
	}
	tok, err := NewTokens()
	if err != nil {
		log.Fatalf("tokens: %v", err)
	}
	ln, err := net.Listen("tcp", *addr)
	if err != nil {
		log.Fatalf("listen %s: %v", *addr, err)
	}
	st := j.State()
	log.Printf("registree-heart broker listening on %s session=%s journal=%s seq=%d head=%.12s",
		ln.Addr(), st.Session, *journalPath, st.Seq, st.Head)
	log.Fatal(NewBroker(j, tok).Serve(ln))
}
