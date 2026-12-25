// swift-tools-version: 6.0
// Every decision and every format of the phone, the notification extension, the
// widgets and the watch app, without any user interface. What can be wrong here
// is therefore tested by `swift test`, on a Mac and on Linux, without a
// simulator. The contract is docs/bell-contract.md.
//
// Sources/BellKit, bottom up:
//   Core      identifiers, framed bytes, untrusted text, the card and its digest
//   Answer    what can be pressed where, and how an answer is signed and reported
//   Notice    sealed pushes, what a notice shows, and what a press on it means
//   State     the hub's state, the list of questions, receipts, the Live Activity
//   Network   addresses, calls and sessions, sending an answer, the watch's messages,
//             and on Apple's systems the pinned connection
//   Pairing   the scanned code, the six digits, proofs with the device's keys
//   Terminal  a host's screen as styled runs, keys, selection and diffs
//
// The apps bring three things: keys (`AnswerSigner`, `SealKey`), folders in the
// App Group, and the screens.

import PackageDescription

// On Linux the package takes CryptoKit's interface from swift-crypto, so that
// the tests run where the host program is developed. On a Mac the manifest names
// no dependency, and none can reach the apps.
#if os(Linux)
let packages: [Package.Dependency] = [
    // 5.4.0
    .package(url: "https://github.com/apple/swift-crypto.git", revision: "df01f95c89b1e93435419ed15ffd51c9d98293db"),
]
let products: [Target.Dependency] = [.product(name: "Crypto", package: "swift-crypto")]
#else
let packages: [Package.Dependency] = []
let products: [Target.Dependency] = []
#endif

let package = Package(
    name: "BellKit",
    platforms: [.iOS("26.0"), .macOS("26.0"), .watchOS("26.0")],
    products: [.library(name: "BellKit", targets: ["BellKit"])],
    dependencies: packages,
    targets: [
        .target(name: "BellKit", dependencies: products),
        .testTarget(name: "BellKitTests", dependencies: ["BellKit"] + products, exclude: ["Fixtures", "Support/tls_hubs.py"]),
    ]
)
