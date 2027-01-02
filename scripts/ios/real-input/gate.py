"""The network between the app and one fixture machine: a TCP relay on 127.0.0.1 that can be cut and joined again."""
import socket
import struct
import threading

# Closing with a zero linger sends a reset, as a machine that went away does with the next packet.
RESET = struct.pack("ii", 1, 0)


class Gate:
    def __init__(self, target_port):
        self.target_port = target_port
        self.open = True
        self.lock = threading.Lock()
        self.pairs = set()
        self.accepted = 0
        self.refused = 0
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.port = self.listener.getsockname()[1]
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self):
        while True:
            try:
                client, _ = self.listener.accept()
            except OSError:
                return
            client.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            with self.lock:
                if not self.open:
                    self.refused += 1
                    self._reset(client)
                    continue
                try:
                    server = socket.create_connection(("127.0.0.1", self.target_port), timeout=5)
                except OSError:
                    self._reset(client)
                    continue
                server.settimeout(None)
                server.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
                self.accepted += 1
                pair = (client, server)
                self.pairs.add(pair)
            for source, sink in (pair, pair[::-1]):
                threading.Thread(target=self._pump, args=(source, sink, pair), daemon=True).start()

    def _pump(self, source, sink, pair):
        try:
            while data := source.recv(65536):
                sink.sendall(data)
            sink.shutdown(socket.SHUT_WR)
            return
        except OSError:
            pass
        with self.lock:
            self.pairs.discard(pair)
        for end in pair:
            end.close()

    @staticmethod
    def _reset(end):
        try:
            end.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, RESET)
        except OSError:
            pass
        end.close()

    def cut(self):
        """Every connection is reset and new ones are too, until `join`."""
        with self.lock:
            self.open = False
            pairs, self.pairs = self.pairs, set()
        for pair in pairs:
            for end in pair:
                # A close alone does not wake the thread that reads from it.
                try:
                    end.shutdown(socket.SHUT_RD)
                except OSError:
                    pass
                self._reset(end)

    def join(self):
        with self.lock:
            self.open = True

    def close(self):
        self.cut()
        self.listener.close()
