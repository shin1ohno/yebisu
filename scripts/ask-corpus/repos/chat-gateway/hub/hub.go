// Package hub fans messages out to the members of a room.
package hub

import "sync"

type Message struct {
	Room string
	From string
	Text string
}

type Client struct {
	Name string
	Send chan Message
}

type Hub struct {
	mu    sync.Mutex
	rooms map[string]map[*Client]struct{}
}

func New() *Hub {
	return &Hub{rooms: map[string]map[*Client]struct{}{}}
}

func (h *Hub) Join(room string, c *Client) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.rooms[room] == nil {
		h.rooms[room] = map[*Client]struct{}{}
	}
	h.rooms[room][c] = struct{}{}
}

func (h *Hub) Leave(room string, c *Client) {
	h.mu.Lock()
	defer h.mu.Unlock()
	delete(h.rooms[room], c)
}

func (h *Hub) Broadcast(m Message) {
	h.mu.Lock()
	defer h.mu.Unlock()
	for c := range h.rooms[m.Room] {
		c.Send <- m
	}
}
