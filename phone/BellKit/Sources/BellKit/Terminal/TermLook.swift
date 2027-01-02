#if canImport(CoreGraphics)
import CoreGraphics
#endif
import Foundation

/// A colour of a terminal, from the names a host sends: the 16 of the palette or
/// `#rrggbb`. The palette is the fork's.
public struct TermColor: Hashable, Sendable {
    public let red: Double
    public let green: Double
    public let blue: Double

    public init(red: Double, green: Double, blue: Double) {
        self.red = red
        self.green = green
        self.blue = blue
    }

    public init?(_ name: String?) {
        guard let name else { return nil }
        if let known = Self.palette[name] {
            self = known
            return
        }
        let digits = name.dropFirst()
        guard name.hasPrefix("#"), digits.utf8.count == 6, digits.allSatisfy(\.isHexDigit), let value = UInt32(digits, radix: 16)
        else { return nil }
        self.init(
            red: Double(value >> 16 & 0xFF) / 255, green: Double(value >> 8 & 0xFF) / 255, blue: Double(value & 0xFF) / 255
        )
    }

    /// Behind everything, unless the program paints its own.
    public static let background = Self(red: 0.07, green: 0.07, blue: 0.09)

    /// The colour of text without one, on this background. A program with a light
    /// theme paints its background and may leave the text to the terminal.
    public var plainInk: Self {
        let light = 0.299 * red + 0.587 * green + 0.114 * blue > 0.55
        return light ? Self(red: 0.1, green: 0.1, blue: 0.1) : Self(red: 0.86, green: 0.86, blue: 0.86)
    }

    private static let palette: [String: Self] = [
        "black": Self(red: 0.1, green: 0.1, blue: 0.1),
        "red": Self(red: 0.87, green: 0.3, blue: 0.3),
        "green": Self(red: 0.45, green: 0.8, blue: 0.4),
        "yellow": Self(red: 0.9, green: 0.78, blue: 0.35),
        "blue": Self(red: 0.35, green: 0.55, blue: 0.95),
        "magenta": Self(red: 0.78, green: 0.45, blue: 0.85),
        "cyan": Self(red: 0.35, green: 0.78, blue: 0.85),
        "white": Self(red: 0.85, green: 0.85, blue: 0.85),
        "bright_black": Self(red: 0.45, green: 0.45, blue: 0.45),
        "bright_red": Self(red: 1, green: 0.45, blue: 0.42),
        "bright_green": Self(red: 0.55, green: 0.92, blue: 0.5),
        "bright_yellow": Self(red: 1, green: 0.9, blue: 0.5),
        "bright_blue": Self(red: 0.5, green: 0.68, blue: 1),
        "bright_magenta": Self(red: 0.9, green: 0.6, blue: 1),
        "bright_cyan": Self(red: 0.5, green: 0.9, blue: 0.95),
        "bright_white": Self(red: 1, green: 1, blue: 1),
    ]
}

extension TermScreen {
    /// The screen's own background: the one most rows end in, so that a program
    /// with a light theme is not framed in dark. The host's own when as many rows
    /// have none.
    public var paper: TermColor {
        var counts: [String: Int] = [:]
        for row in rows where !row.isEmpty { counts[Self.fill(row) ?? "", default: 0] += 1 }
        let most = counts.max { ($0.value, $1.key) < ($1.value, $0.key) }
        return TermColor(most?.key) ?? .background
    }

    /// The cells a row covers.
    public static func span(_ row: [Run]) -> Int {
        row.reduce(0) { $0 + cells($1.text) }
    }

    /// The cells of the widest row. A host may count a character narrower than it
    /// is drawn here.
    public var width: Int { rows.reduce(columns) { max($0, Self.span($1)) } }
}

/// How the person wants to see a terminal.
public enum TermZoom: Hashable, Sendable {
    /// So many times the size it opens with.
    case times(CGFloat)
    /// All columns at once.
    case whole
}

/// How large a terminal is drawn. It keeps the size it has on its host, so a wide
/// one shows either all of its columns, or text that can be read.
public struct TermFit: Hashable, Sendable {
    /// The cells of a row, and the points there are for them.
    public var columns: Int
    public var room: CGFloat
    /// The width of a cell for each point of the font's size.
    public var ratio: CGFloat
    /// The smallest size that is read with ease.
    public var readable: CGFloat
    /// Pixels in a point.
    public var scale: CGFloat

    static let least: CGFloat = 3
    static let most: CGFloat = 28
    /// A layer wider than this many pixels is not drawn at all.
    static let widestLayer: CGFloat = 16_000

    public init(columns: Int, room: CGFloat, ratio: CGFloat, readable: CGFloat, scale: CGFloat) {
        self.columns = max(columns, 1)
        self.room = room
        self.ratio = ratio
        self.readable = readable
        self.scale = max(scale, 1)
    }

    /// The size at which every column is on the display, and never a huge one.
    public var whole: CGFloat {
        limited(min(14, room / (CGFloat(columns) * ratio)))
    }

    /// The size a terminal opens with.
    public var first: CGFloat { limited(max(whole, readable)) }

    /// The size to draw at, while two fingers change it by `pinch`.
    public func size(_ zoom: TermZoom, pinch: CGFloat = 1) -> CGFloat {
        switch zoom {
        case let .times(times): limited(first * times * pinch)
        case .whole: limited(whole * pinch)
        }
    }

    /// The zoom after `size` has changed by `factor`. What could not be drawn is
    /// not remembered, or the way back would seem to do nothing.
    public func zoomed(_ zoom: TermZoom, by factor: CGFloat) -> TermZoom {
        .times(size(zoom, pinch: factor) / first)
    }

    /// `size` as far as it can be drawn.
    func limited(_ size: CGFloat) -> CGFloat {
        let most = min(Self.most, Self.widestLayer / (CGFloat(columns) * ratio * scale))
        return min(max(size, Self.least), max(most, Self.least))
    }
}
