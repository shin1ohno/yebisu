// Sends hardware key events to a booted Simulator, the way Simulator.app forwards the Mac's own keyboard:
// a key-down and a key-up are separate messages, so a key can be held, which XCUITest's typeKey cannot do.
//
//   simkeys <udid>     reads lines from stdin: "down <usage>", "up <usage>", "sleep <ms>"
//                      <usage> is a USB HID keyboard usage (4 is A). Answers "ok" or "error: ..." per line,
//                      "ok <ms>" for a sleep with how long it really was.
//
// Built without ARC: `init` sent through objc_msgSend would be released once too often.
// CoreSimulator and SimulatorKit have no public headers; every name is looked up and reported when missing.
#import <Foundation/Foundation.h>
#import <dlfcn.h>
#import <mach/mach_time.h>
#import <objc/message.h>
#import <objc/runtime.h>
#import <pthread/qos.h>

typedef void *(*KeyboardMessage)(int usage, int direction);

static void fail(NSString *what) {
  printf("error: %s\n", what.UTF8String);
  exit(1);
}

/// Waits and returns how long it was. usleep(30000) took some 160 ms on a CI machine, where this process counts as
/// background work; the last milliseconds are spent waiting awake.
static double rest(int milliseconds) {
  mach_timebase_info_data_t base;
  mach_timebase_info(&base);
  uint64_t start = mach_absolute_time(), tick = NSEC_PER_MSEC * base.denom / base.numer;
  uint64_t end = start + milliseconds * tick;
  if (milliseconds > 5) mach_wait_until(end - 5 * tick);
  while (mach_absolute_time() < end) {
  }
  return (double)(mach_absolute_time() - start) / tick;
}

int main(int argc, const char **argv) {
  @autoreleasepool {
    if (argc != 2) fail(@"usage: simkeys <udid>");
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    // Not released: it lasts as long as the process.
    [[NSProcessInfo.processInfo beginActivityWithOptions:NSActivityUserInitiated | NSActivityLatencyCritical
                                                  reason:@"keys with the timing of a person"] retain];
    setvbuf(stdout, NULL, _IOLBF, 0);
    NSString *developer = NSProcessInfo.processInfo.environment[@"DEVELOPER_DIR"];
    if (!developer) fail(@"DEVELOPER_DIR is not set");
    if (!dlopen("/Library/Developer/PrivateFrameworks/CoreSimulator.framework/CoreSimulator", RTLD_NOW | RTLD_GLOBAL))
      fail([NSString stringWithFormat:@"CoreSimulator: %s", dlerror()]);
    void *kit = NULL;
    for (NSString *relative in @[
           @"Library/PrivateFrameworks/SimulatorKit.framework/SimulatorKit",
           @"../SharedFrameworks/SimulatorKit.framework/SimulatorKit",
         ]) {
      NSString *path = [developer stringByAppendingPathComponent:relative];
      kit = dlopen(path.UTF8String, RTLD_NOW | RTLD_GLOBAL);
      printf("# %s %s\n", path.UTF8String, kit ? "loaded" : dlerror());
      if (kit) break;
    }
    if (!kit) fail(@"SimulatorKit did not load");
    KeyboardMessage message = (KeyboardMessage)dlsym(kit, "IndigoHIDMessageForKeyboardArbitrary");
    if (!message) fail(@"no IndigoHIDMessageForKeyboardArbitrary");
    Class clientClass = objc_lookUpClass("_TtC12SimulatorKit24SimDeviceLegacyHIDClient");
    if (!clientClass) clientClass = objc_lookUpClass("SimDeviceLegacyHIDClient");
    if (!clientClass) fail(@"no SimDeviceLegacyHIDClient");

    NSError *error = nil;
    Class contextClass = objc_lookUpClass("SimServiceContext");
    if (!contextClass) fail(@"no SimServiceContext");
    id context = ((id(*)(id, SEL, id, NSError **))objc_msgSend)(
        contextClass, NSSelectorFromString(@"sharedServiceContextForDeveloperDir:error:"), developer, &error);
    if (!context) fail([NSString stringWithFormat:@"context: %@", error]);
    id set = ((id(*)(id, SEL, NSError **))objc_msgSend)(
        context, NSSelectorFromString(@"defaultDeviceSetWithError:"), &error);
    if (!set) fail([NSString stringWithFormat:@"device set: %@", error]);
    NSString *wanted = @(argv[1]);
    id device = nil;
    for (id candidate in [set valueForKey:@"devices"]) {
      if ([[[candidate valueForKey:@"UDID"] UUIDString] caseInsensitiveCompare:wanted] == NSOrderedSame) device = candidate;
    }
    if (!device) fail(@"no such device");
    id client = ((id(*)(id, SEL, id, NSError **))objc_msgSend)(
        [clientClass alloc], NSSelectorFromString(@"initWithDevice:error:"), device, &error);
    if (!client) fail([NSString stringWithFormat:@"client: %@", error]);
    SEL send = NSSelectorFromString(@"sendWithMessage:freeWhenDone:completionQueue:completion:");
    if (![client respondsToSelector:send]) fail(@"the client has no sendWithMessage:");
    printf("ready\n");

    dispatch_queue_t queue = dispatch_queue_create("simkeys", DISPATCH_QUEUE_SERIAL);
    char line[256];
    while (fgets(line, sizeof line, stdin)) {
      char verb[32] = {0};
      int value = 0;
      if (sscanf(line, "%31s %d", verb, &value) != 2) {
        printf("error: %s", line);
        continue;
      }
      if (strcmp(verb, "sleep") == 0) {
        printf("ok %.0f\n", rest(value));
        continue;
      }
      int direction = strcmp(verb, "down") == 0 ? 1 : strcmp(verb, "up") == 0 ? 2 : 0;
      if (direction == 0) {
        printf("error: %s", line);
        continue;
      }
      dispatch_semaphore_t done = dispatch_semaphore_create(0);
      __block NSString *failure = nil;
      ((void (*)(id, SEL, void *, BOOL, dispatch_queue_t, void (^)(NSError *)))objc_msgSend)(
          client, send, message(value, direction), YES, queue, ^(NSError *problem) {
            failure = [problem.description copy];
            dispatch_semaphore_signal(done);
          });
      if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) != 0)
        failure = @"no completion in 5 s";
      if (failure) printf("error: %s\n", failure.UTF8String);
      else printf("ok\n");
    }
  }
  return 0;
}
