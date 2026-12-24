package hub

import "testing"

func TestBroadcastReachesRoomOnly(t *testing.T) {
	h := New()
	a := &Client{Name: "a", Send: make(chan Message, 1)}
	b := &Client{Name: "b", Send: make(chan Message, 1)}
	h.Join("tea", a)
	h.Join("coffee", b)
	h.Broadcast(Message{Room: "tea", From: "a", Text: "hi"})
	if len(a.Send) != 1 || len(b.Send) != 0 {
		t.Fatalf("got %d and %d messages", len(a.Send), len(b.Send))
	}
}
