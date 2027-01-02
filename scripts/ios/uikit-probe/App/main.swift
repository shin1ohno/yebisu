import UIKit

// Installed before UIApplicationMain so that the first turns are counted too.
MainActor.assumeIsolated { Recorder.shared.start() }
_ = UIApplicationMain(
    CommandLine.argc, CommandLine.unsafeArgv,
    NSStringFromClass(ProbeApplication.self), NSStringFromClass(AppDelegate.self))
