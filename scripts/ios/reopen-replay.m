// Loaded into the unmodified Simulator app by reopen-check.py. iPadOS ends the
// process with its last scene, so a Simulator never shows what a Mac does:
// the window closes, the process stays, and a new scene connects. This library
// tells the app's own scene delegate exactly that, with the connection options
// UIKit gave it at launch.
//
// The check writes a command file into $REOPEN_REPLAY_DIR; the library takes
// it, acts on the main thread and writes the answer to NAME.done.
//   close       the scene resigns, enters the background and disconnects
//   open        the scene connects, enters the foreground and becomes active
//   state       the qa.state value shown by a visible window, or nothing
//   type-X      types the letter X if the first responder takes text: ok, or
//               the class of the responder that does not
#import <UIKit/UIKit.h>
#import <objc/runtime.h>

static NSString *directory;
static UISceneConnectionOptions *launchOptions;
static UIWindowScene *scene;
static id<UIWindowSceneDelegate> delegate;
static IMP realConnect;

static void keepConnect(id self, SEL command, UIScene *connected, UISceneSession *session, UISceneConnectionOptions *options) {
  if (!launchOptions && [connected isKindOfClass:UIWindowScene.class]) {
    launchOptions = options;
    scene = (UIWindowScene *)connected;
    delegate = self;
  }
  ((void (*)(id, SEL, id, id, id))realConnect)(self, command, connected, session, options);
}

static NSString *state(void) {
  for (UIWindow *window in scene.windows) {
    // The closed window stays on the replayed scene, hidden.
    if (window.hidden) continue;
    for (UIView *view in window.subviews)
      for (id element in view.accessibilityElements)
        if ([element respondsToSelector:@selector(accessibilityIdentifier)] && [[element accessibilityIdentifier] isEqual:@"qa.state"])
          return [element accessibilityValue];
  }
  return @"";
}

static UIView *firstResponder(UIView *view) {
  if (view.isFirstResponder) return view;
  for (UIView *child in view.subviews) {
    UIView *found = firstResponder(child);
    if (found) return found;
  }
  return nil;
}

static NSString *type(NSString *letter) {
  for (UIWindow *window in scene.windows) {
    UIView *view = window.isKeyWindow && !window.hidden ? firstResponder(window) : nil;
    if (!view) continue;
    if (![view conformsToProtocol:@protocol(UIKeyInput)]) return NSStringFromClass(view.class);
    [(id<UIKeyInput>)view insertText:letter];
    return @"ok";
  }
  return @"no first responder in the key window";
}

static NSString *run(NSString *command) {
  if ([command isEqual:@"state"]) return state();
  if ([command hasPrefix:@"type-"]) return type([command substringFromIndex:5]);
  if (!launchOptions) return @"no scene connected";
  if ([command isEqual:@"close"]) {
    [delegate sceneWillResignActive:scene];
    [delegate sceneDidEnterBackground:scene];
    [delegate sceneDidDisconnect:scene];
    return @"ok";
  }
  if ([command isEqual:@"open"]) {
    [delegate scene:scene willConnectToSession:scene.session options:launchOptions];
    [delegate sceneWillEnterForeground:scene];
    [delegate sceneDidBecomeActive:scene];
    return @"ok";
  }
  return @"unknown command";
}

__attribute__((constructor)) static void start(void) {
  const char *path = getenv("REOPEN_REPLAY_DIR");
  if (!path) return;
  directory = @(path);
  [NSNotificationCenter.defaultCenter addObserverForName:UIApplicationDidFinishLaunchingNotification object:nil queue:nil usingBlock:^(NSNotification *note) {
    Method connect = class_getInstanceMethod(NSClassFromString(@"HerdrSceneDelegate"), @selector(scene:willConnectToSession:options:));
    if (connect) realConnect = method_setImplementation(connect, (IMP)keepConnect);
  }];
  [NSTimer scheduledTimerWithTimeInterval:0.05 repeats:YES block:^(NSTimer *timer) {
    for (NSString *name in [NSFileManager.defaultManager contentsOfDirectoryAtPath:directory error:nil]) {
      if (![name hasSuffix:@".command"]) continue;
      NSString *file = [directory stringByAppendingPathComponent:name];
      NSString *command = name.stringByDeletingPathExtension;
      if (![NSFileManager.defaultManager removeItemAtPath:file error:nil]) continue;
      [run(command) writeToFile:[[directory stringByAppendingPathComponent:command] stringByAppendingPathExtension:@"done"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
    }
  }];
}
