import Foundation

/// Accepts one client after another on 127.0.0.1 and answers each line it sends with one line.
/// The probe app and the typing UI test both use it.
struct LineServer {
    let port: UInt16
    let answer: (String) -> String?

    /// Serves until `answer` returns nil, on the calling thread. Returns why it stopped.
    @discardableResult
    func run() -> String {
        let listener = socket(AF_INET, SOCK_STREAM, 0)
        guard listener >= 0 else { return "socket: \(errno)" }
        defer { close(listener) }
        var yes: Int32 = 1
        setsockopt(listener, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = port.bigEndian
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        let bound = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(listener, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bound == 0, listen(listener, 4) == 0 else { return "bind: \(errno)" }
        while true {
            let client = accept(listener, nil, nil)
            if client < 0 { return "accept: \(errno)" }
            setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout<Int32>.size))
            let goesOn = serve(client)
            close(client)
            if !goesOn { return "stopped" }
        }
    }

    private func serve(_ client: Int32) -> Bool {
        var pending = Data()
        var chunk = [UInt8](repeating: 0, count: 65536)
        while true {
            let count = read(client, &chunk, chunk.count)
            if count <= 0 { return true }
            pending.append(contentsOf: chunk[0..<count])
            while let end = pending.firstIndex(of: 0x0A) {
                let line = String(decoding: pending[pending.startIndex..<end], as: UTF8.self)
                pending = Data(pending[pending.index(after: end)...])
                guard let reply = answer(line) else { return false }
                var out = Array(reply.utf8) + [0x0A]
                while !out.isEmpty {
                    let sent = write(client, out, out.count)
                    if sent <= 0 { return true }
                    out.removeFirst(sent)
                }
            }
        }
    }
}
