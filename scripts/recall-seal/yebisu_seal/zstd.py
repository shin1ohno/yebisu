"""Unpacks zstd frames (RFC 8878), because `export` writes them and Python has
no decoder of its own before 3.14. No dictionaries; checksums are not looked
at, since the segments carry digests of their own.

Input is untrusted: every size is checked against what is left and against the
caller's limit before anything is copied.
"""

MAGIC = 0xFD2FB528
BLOCK_MAX = 128 << 10


class ZstdError(Exception):
    pass


def _need(condition, what):
    if not condition:
        raise ZstdError(what)


class _Forward:
    """Bits from the front, lowest first: table descriptions."""

    def __init__(self, data, at):
        self.data, self.bit = data, at * 8

    def read(self, count):
        first = self.bit >> 3
        _need(first < len(self.data), "table ends early")
        value = int.from_bytes(self.data[first:first + 4], "little") >> (self.bit & 7)
        self.bit += count
        return value & ((1 << count) - 1)

    def byte(self):
        end = (self.bit + 7) >> 3
        _need(end <= len(self.data), "table ends early")
        return end


class _Backward:
    """Bits from the end, below a final 1 that marks where they start.

    Eight zero bytes stand in front so that the last symbols can be looked at
    with the full table width; `spent` tells whether they were really used.
    """

    PAD = 64

    def __init__(self, data):
        _need(data and data[-1], "stream without an end mark")
        self.data = bytes(8) + data + bytes(8)
        self.bit = self.PAD + len(data) * 8 - 9 + data[-1].bit_length()

    def read(self, count):
        self.bit -= count
        _need(self.bit >= self.PAD - 32, "stream ends early")
        first = self.bit >> 3
        return int.from_bytes(self.data[first:first + 8], "little") >> (self.bit & 7) & ((1 << count) - 1)

    def spent(self):
        return self.bit < self.PAD


def _fse_table(norm, log):
    size = 1 << log
    symbols, following, high = [0] * size, {}, size
    for symbol, share in enumerate(norm):
        if share == -1:
            high -= 1
            symbols[high] = symbol
            following[symbol] = 1
    step, at = (size >> 1) + (size >> 3) + 3, 0
    for symbol, share in enumerate(norm):
        if share <= 0:
            continue
        following[symbol] = share
        for _ in range(share):
            symbols[at] = symbol
            at = (at + step) & (size - 1)
            while at >= high:
                at = (at + step) & (size - 1)
    _need(at == 0, "table does not fill")
    table = []
    for symbol in symbols:
        state = following[symbol]
        following[symbol] = state + 1
        bits = log - state.bit_length() + 1
        table.append((symbol, bits, (state << bits) - size))
    return table, log


def _read_fse(data, at, max_log, max_symbols):
    bits = _Forward(data, at)
    log = bits.read(4) + 5
    _need(log <= max_log, "table too large")
    left, norm = 1 << log, []
    while left > 0:
        _need(len(norm) < max_symbols, "too many symbols")
        width = (left + 1).bit_length()
        value = bits.read(width)
        low = (1 << (width - 1)) - 1
        short = (1 << width) - 1 - (left + 1)
        if value & low < short:
            bits.bit -= 1
            value &= low
        elif value > low:
            value -= short
        share = value - 1
        left -= abs(share)
        norm.append(share)
        if share == 0:
            again = 3
            while again == 3:
                again = bits.read(2)
                norm.extend([0] * again)
    _need(left == 0 and len(norm) <= max_symbols, "table does not add up")
    return _fse_table(norm, log), bits.byte()


def _huffman_weights(data, at):
    head = data[at]
    at += 1
    if head >= 128:
        count = head - 127
        end = at + (count + 1) // 2
        _need(end <= len(data), "weights end early")
        weights = []
        for byte in data[at:end]:
            weights += [byte >> 4, byte & 15]
        return weights[:count], end
    end = at + head
    _need(end <= len(data), "weights end early")
    (table, log), start = _read_fse(data[:end], at, 6, 256)
    stream = _Backward(data[start:end])
    states, weights, turn = [stream.read(log), stream.read(log)], [], 0
    while True:
        symbol, bits, base = table[states[turn]]
        weights.append(symbol)
        _need(len(weights) < 256, "too many weights")
        # The stream is over when the next step asks for more than is left.
        if stream.bit - bits < stream.PAD:
            weights.append(table[states[1 - turn]][0])
            return weights, end
        states[turn] = base + stream.read(bits)
        turn = 1 - turn


def _huffman(data, at):
    weights, end = _huffman_weights(data, at)
    total = sum(1 << (weight - 1) for weight in weights if weight)
    _need(total > 0, "empty tree")
    longest = total.bit_length()
    rest = (1 << longest) - total
    _need(longest <= 11 and rest & (rest - 1) == 0, "tree does not add up")
    weights.append(rest.bit_length())
    table = []
    for weight in range(1, longest + 1):
        for symbol, have in enumerate(weights):
            if have == weight:
                table += [(symbol, longest + 1 - weight)] * (1 << (weight - 1))
    _need(len(table) == 1 << longest, "tree does not fill")
    return (table, longest), end


def _huffman_stream(tree, data, count):
    table, longest = tree
    stream = _Backward(data)
    bits, at, mask, out = stream.data, stream.bit, (1 << longest) - 1, bytearray()
    for _ in range(count):
        look = at - longest
        first = look >> 3
        symbol, used = table[int.from_bytes(bits[first:first + 3], "little") >> (look & 7) & mask]
        out.append(symbol)
        at -= used
        if at < stream.PAD:
            break
    _need(len(out) == count and at == stream.PAD, "literals end wrong")
    return out


LENGTHS = ([(n, 0) for n in range(16)] + [(16, 1), (18, 1), (20, 1), (22, 1), (24, 2), (28, 2), (32, 3), (40, 3)]
           + [(48, 4), (64, 6)] + [(1 << n, n) for n in range(7, 17)])
MATCHES = ([(n + 3, 0) for n in range(32)] + [(35, 1), (37, 1), (39, 1), (41, 1), (43, 2), (47, 2), (51, 3), (59, 3)]
           + [(67, 4), (83, 4), (99, 5)] + [((1 << n) + 3, n) for n in range(7, 17)])
_LENGTH_NORM = [4, 3] + [2] * 11 + [1] * 3 + [2] * 9 + [3, 2] + [1] * 5 + [-1] * 4
_OFFSET_NORM = [1] * 6 + [2] * 3 + [1] * 15 + [-1] * 5
_MATCH_NORM = [1, 4, 3] + [2] * 6 + [1] * 37 + [-1] * 7
_KINDS = (  # length codes, offsets, match lengths: default table, largest log, symbols
    (_fse_table(_LENGTH_NORM, 6), 9, 36),
    (_fse_table(_OFFSET_NORM, 5), 8, 32),
    (_fse_table(_MATCH_NORM, 6), 9, 53),
)


class _Frame:
    def __init__(self, limit):
        self.out, self.limit = bytearray(), limit
        self.tree, self.tables, self.repeats = None, [None, None, None], [1, 4, 8]

    def literals(self, data):
        _need(data, "empty block")
        kind, form = data[0] & 3, data[0] >> 2 & 3
        if kind < 2:
            head = (1, 2, 1, 3)[form]
            size = int.from_bytes(data[:head], "little") >> (3 if head == 1 else 4)
            _need(size <= BLOCK_MAX, "literals too large")
            if kind == 1:
                _need(len(data) > head, "literals end early")
                return data[head:head + 1] * size, head + 1
            _need(len(data) >= head + size, "literals end early")
            return data[head:head + size], head + size
        head, wide = ((3, 10), (3, 10), (4, 14), (5, 18))[form]
        packed = int.from_bytes(data[:head], "little") >> 4
        size, used = packed & ((1 << wide) - 1), packed >> wide
        end = head + used
        _need(size <= BLOCK_MAX and len(data) >= end and used, "literals end early")
        at = head
        if kind == 2:
            self.tree, at = _huffman(data[:end], head)
        _need(self.tree is not None, "no tree to use again")
        if form == 0:
            return _huffman_stream(self.tree, data[at:end], size), end
        _need(end - at > 6, "no jump table")
        lengths = [int.from_bytes(data[at + n:at + n + 2], "little") for n in (0, 2, 4)]
        at, part, out = at + 6, (size + 3) // 4, bytearray()
        for number in range(4):
            stop = at + lengths[number] if number < 3 else end
            _need(at < stop <= end, "jump table points outside")
            want = part if number < 3 else size - 3 * part
            _need(want >= 0, "literals too short for four streams")
            out += _huffman_stream(self.tree, data[at:stop], want)
            at = stop
        return out, end

    def table(self, which, mode, data, at):
        default, max_log, symbols = _KINDS[which]
        if mode == 0:
            self.tables[which] = default
        elif mode == 1:
            _need(at < len(data) and data[at] < symbols, "bad single symbol")
            self.tables[which] = [(data[at], 0, 0)], 0
            at += 1
        elif mode == 2:
            self.tables[which], at = _read_fse(data, at, max_log, symbols)
        _need(self.tables[which] is not None, "no table to use again")
        return at

    def offset(self, value, length):
        repeats = self.repeats
        if value > 3:
            self.repeats = [value - 3, repeats[0], repeats[1]]
        else:
            index = value - 1 + (length == 0)
            if index:
                found = repeats[index] if index < 3 else repeats[0] - 1
                rest = [old for place, old in enumerate(repeats) if place != index]
                self.repeats = [found] + rest[:2]
        return self.repeats[0]

    def block(self, data):
        literals, at = self.literals(data)
        out, start = self.out, len(self.out)
        _need(at < len(data), "block without sequences")
        count = data[at]
        at += 1
        if count >= 128:
            extra = 1 if count < 255 else 2
            _need(at + extra <= len(data), "block ends early")
            count = ((count - 128) << 8) + data[at] if extra == 1 else int.from_bytes(data[at:at + 2], "little") + 0x7F00
            at += extra
        if count == 0:
            self.room(len(literals))
            out += literals
            return
        _need(at < len(data), "block ends early")
        modes = data[at]
        at += 1
        for which, shift in ((0, 6), (1, 4), (2, 2)):
            at = self.table(which, modes >> shift & 3, data, at)
        (lengths, length_log), (offsets, offset_log), (matches, match_log) = self.tables
        stream = _Backward(data[at:])
        read = stream.read
        length_state, offset_state, match_state = read(length_log), read(offset_log), read(match_log)
        taken = 0
        for left in range(count - 1, -1, -1):
            length_code, length_bits, length_base = lengths[length_state]
            offset_code, offset_bits, offset_base = offsets[offset_state]
            match_code, match_bits, match_base = matches[match_state]
            value = (1 << offset_code) + read(offset_code)
            base, bits = MATCHES[match_code]
            match = base + (read(bits) if bits else 0)
            base, bits = LENGTHS[length_code]
            length = base + (read(bits) if bits else 0)
            if left:
                length_state = length_base + read(length_bits)
                match_state = match_base + read(match_bits)
                offset_state = offset_base + read(offset_bits)
            offset = self.offset(value, length)
            _need(taken + length <= len(literals), "sequence without literals")
            out += literals[taken:taken + length]
            taken += length
            _need(0 < offset <= len(out), "match before the start")
            _need(len(out) - start + match <= BLOCK_MAX, "block too large")
            self.room(match)
            first = len(out) - offset
            if match <= offset:
                out += out[first:first + match]
            else:
                piece = bytes(out[first:])
                out += (piece * (match // offset + 1))[:match]
        _need(not stream.spent() and stream.bit == stream.PAD, "sequences end wrong")
        self.room(len(literals) - taken)
        out += literals[taken:]

    def room(self, more):
        _need(len(self.out) + more <= self.limit, "larger than allowed")


def decompress(data, limit):
    """All frames of `data`, at most `limit` bytes unpacked."""
    data, at, done = bytes(data), 0, bytearray()
    while at < len(data):
        _need(at + 5 <= len(data), "frame ends early")
        magic = int.from_bytes(data[at:at + 4], "little")
        if magic & 0xFFFFFFF0 == 0x184D2A50:
            at += 8 + int.from_bytes(data[at + 4:at + 8], "little")
            continue
        _need(magic == MAGIC, "not a zstd frame")
        about = data[at + 4]
        at += 5
        single = about >> 5 & 1
        _need(not about & 3 and not about & 8, "frame with a dictionary")
        at += 1 - single
        size = (single, 2, 4, 8)[about >> 6]
        told = int.from_bytes(data[at:at + size], "little") + (256 if size == 2 else 0) if size else None
        _need(told is None or told <= limit - len(done), "larger than allowed")
        at += size
        frame, last = _Frame(limit - len(done)), 0
        while not last:
            _need(at + 3 <= len(data), "block ends early")
            head = int.from_bytes(data[at:at + 3], "little")
            last, kind, size = head & 1, head >> 1 & 3, head >> 3
            at += 3
            used = 1 if kind == 1 else size
            _need(kind != 3 and size <= BLOCK_MAX and at + used <= len(data), "bad block")
            if kind == 2:
                frame.block(data[at:at + size])
            else:
                frame.room(size)
                frame.out += data[at:at + 1] * size if kind == 1 else data[at:at + size]
            at += used
        _need(told is None or told == len(frame.out), "wrong size")
        at += 4 if about & 4 else 0
        done += frame.out
    return bytes(done)
