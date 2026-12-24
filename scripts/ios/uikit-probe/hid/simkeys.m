// Sends hardware key events to a booted Simulator, the way Simulator.app forwards the Mac's own keyboard:
// a key-down and a key-up are separate messages, so a key can be held, which XCUITest's typeKey cannot do.
//
//   simkeys <udid>     reads lines from stdin: "down <usage>", "up <usage>", "sleep <ms>"
//                      <usage> is a USB HID keyboard usage (4 is A). Answers "ok" or "error: ..." per line.
//
// Built without ARC: `init` sent through objc_msgSend would be released once too often.
// CoreSimulator and SimulatorKit have no public headers; every name is looked up and reported when missing.
#import <Foundation/Foundation.h>
#import <dlfcn.h>
#import <objc/message.h>
#import <objc/runtime.h>
#import <unistd.h>

typedef void *(*KeyboardMessage)(int usage, int direction);

static void fail(NSString *what) {
  printf("error: %s\n", what.UTF8String);
  exit(1);
}

int main(int argc, const char **argv) {
  @autoreleasepool {
    if (argc != 2) fail(@"usage: simkeys <udid>");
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
        usleep((useconds_t)value * 1000);
        printf("ok\n");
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
