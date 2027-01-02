/// Why bytes from outside were refused. A case names a field, never its
/// content, so an error can be logged.
public enum BellError: Error, Equatable, Sendable {
    /// A version other than 1.
    case version
    /// Not the lower-case hex of the expected length.
    case identifier(String)
    /// Not base64url without padding, or the wrong length.
    case encoding(String)
    /// Longer than the contract allows, or empty where something is required.
    case size(String)
    /// Characters that could hide or reorder text.
    case characters(String)
    /// Fields that contradict each other.
    case shape(String)
    /// The digest does not match the shown content.
    case digest
    /// Not a point on P-256.
    case key
    /// A signature of the wrong length.
    case signature
    /// Sealed bytes that no key of this device opens.
    case open
}
