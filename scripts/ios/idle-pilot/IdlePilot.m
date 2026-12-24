// Pilot (never merged): loaded into the Simulator app with dlopen to study XCTest's animation count.
//
// XCTest counts -[UIViewAnimationState animationDidStart:] against animationDidStop:finished: and
// waits up to 60 s while the count is above zero. Modes (YEBISU_IDLE_PILOT_MODE):
//   noanim  UIView animations off, and kept off
//   trace   records every state's open starts and names the ones that never stop
//   balance trace, plus one XCTest stop for each start that can no longer stop
//   leak    one extra XCTest start, so the stall is certain (the control)
#import <QuartzCore/QuartzCore.h>
#import <UIKit/UIKit.h>
#import <execinfo.h>
#import <objc/message.h>
#import <objc/runtime.h>

static NSFileHandle *out;
static CFTimeInterval origin;
static int liveOpen, phantom, starts, stops, repaired;
static BOOL balance;
static char ledgerKey;

static void emit(NSDictionary *fields) {
  NSMutableDictionary *record = [fields mutableCopy];
  record[@"t"] = @(round((CACurrentMediaTime() - origin) * 1000) / 1000);
  record[@"wall"] = @(NSDate.date.timeIntervalSince1970);
  record[@"pid"] = @(getpid());
  NSMutableData *line = [[NSJSONSerialization dataWithJSONObject:record options:NSJSONWritingSortedKeys error:nil] mutableCopy];
  [line appendBytes:"\n" length:1];
  [out writeData:line error:nil];
}

static BOOL xctestBusy(BOOL *known) {
  Class notifier = NSClassFromString(@"XCTAnimationsIdleNotifier");
  SEL ask = NSSelectorFromString(@"isAnimationInProgress");
  BOOL usable = notifier && [notifier respondsToSelector:ask];
  if (known) *known = usable;
  return usable && ((BOOL(*)(id, SEL))objc_msgSend)(notifier, ask);
}

static void tellXCTest(NSString *name) {
  Class notifier = NSClassFromString(@"XCTAnimationsIdleNotifier");
  SEL tell = NSSelectorFromString(name);
  if ([notifier respondsToSelector:tell]) ((void (*)(id, SEL))objc_msgSend)(notifier, tell);
}

static void stateFreed(int open, NSArray *history);

@interface IPLedger : NSObject {
 @public
  int open;
  CFTimeInterval first;
  NSMutableArray *history;
}
@end
@implementation IPLedger
- (instancetype)init {
  self = [super init];
  first = CACurrentMediaTime();
  history = [NSMutableArray array];
  return self;
}
- (void)note:(NSDictionary *)entry {
  if (history.count < 40) [history addObject:entry];
}
- (void)dealloc {
  if (open <= 0) return;
  int count = open;
  NSArray *entries = history;
  dispatch_async(dispatch_get_main_queue(), ^{ stateFreed(count, entries); });
}
@end

static NSHashTable<IPLedger *> *ledgers;

static IPLedger *ledgerOf(id state) {
  IPLedger *ledger = objc_getAssociatedObject(state, &ledgerKey);
  if (!ledger) {
    ledger = [IPLedger new];
    objc_setAssociatedObject(state, &ledgerKey, ledger, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    [ledgers addObject:ledger];
  }
  return ledger;
}

static NSNumber *now(void) { return @(round((CACurrentMediaTime() - origin) * 1000) / 1000); }

static NSString *keyOf(CAAnimation *animation) {
  return [animation isKindOfClass:CAPropertyAnimation.class] ? ((CAPropertyAnimation *)animation).keyPath ?: @"?"
                                                              : NSStringFromClass(animation.class) ?: @"nil";
}

static NSArray *readable(NSArray *history) {
  NSMutableArray *result = [NSMutableArray array];
  for (NSDictionary *entry in history) {
    NSData *frames = entry[@"stack"];
    if (!frames) { [result addObject:entry]; continue; }
    int count = (int)(frames.length / sizeof(void *));
    char **names = backtrace_symbols(frames.bytes, count);
    NSMutableArray *stack = [NSMutableArray array];
    for (int i = 2; names && i < count; i++) {
      NSString *name = @(names[i]);
      NSRange at = [name rangeOfString:@" 0x"];
      NSString *tail = at.location == NSNotFound ? name : [name substringFromIndex:MIN(at.location + 20, name.length)];
      [stack addObject:[tail stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet]];
    }
    free(names);
    NSMutableDictionary *copy = [entry mutableCopy];
    copy[@"stack"] = stack;
    [result addObject:copy];
  }
  return result;
}

static void flush(void) {
  if (!balance || liveOpen != 0 || phantom <= 0) return;
  int budget = phantom, told = 0;
  phantom = 0;
  BOOL before = xctestBusy(NULL);
  while (told < budget && liveOpen == 0 && xctestBusy(NULL)) { tellXCTest(@"animationDidStop"); told++; }
  repaired += told;
  emit(@{@"event" : @"balanced", @"told" : @(told), @"budget" : @(budget), @"before" : @(before), @"after" : @(xctestBusy(NULL))});
}

static void stateFreed(int open, NSArray *history) {
  liveOpen -= open;
  phantom += open;
  emit(@{@"event" : @"freed-open", @"open" : @(open), @"live" : @(liveOpen), @"phantom" : @(phantom), @"history" : readable(history)});
  dispatch_async(dispatch_get_main_queue(), ^{ flush(); });
}

static void hookStates(void) {
  ledgers = [NSHashTable weakObjectsHashTable];
  Class state = NSClassFromString(@"UIViewAnimationState");
  Method start = class_getInstanceMethod(state, NSSelectorFromString(@"animationDidStart:"));
  Method stop = class_getInstanceMethod(state, NSSelectorFromString(@"animationDidStop:finished:"));
  Method add = class_getInstanceMethod(CALayer.class, @selector(addAnimation:forKey:));
  emit(@{@"event" : @"hook", @"start" : @(start != NULL), @"stop" : @(stop != NULL)});
  if (!start || !stop) return;
  void (*oldStart)(id, SEL, id) = (void *)method_getImplementation(start);
  method_setImplementation(start, imp_implementationWithBlock(^(id self, CAAnimation *animation) {
    IPLedger *ledger = ledgerOf(self);
    ledger->open++;
    liveOpen++;
    starts++;
    [ledger note:@{@"at" : now(), @"did" : @"start", @"key" : keyOf(animation), @"id" : [NSString stringWithFormat:@"%p", animation]}];
    oldStart(self, NSSelectorFromString(@"animationDidStart:"), animation);
  }));
  void (*oldStop)(id, SEL, id, BOOL) = (void *)method_getImplementation(stop);
  method_setImplementation(stop, imp_implementationWithBlock(^(id self, CAAnimation *animation, BOOL finished) {
    IPLedger *ledger = objc_getAssociatedObject(self, &ledgerKey);
    stops++;
    if (ledger && ledger->open > 0) {
      ledger->open--;
      liveOpen--;
    }
    [ledger note:@{@"at" : now(), @"did" : @"stop", @"key" : keyOf(animation), @"id" : [NSString stringWithFormat:@"%p", animation], @"finished" : @(finished)}];
    oldStop(self, NSSelectorFromString(@"animationDidStop:finished:"), animation, finished);
    if (liveOpen == 0 && phantom > 0) dispatch_async(dispatch_get_main_queue(), ^{ flush(); });
  }));
  void (*oldAdd)(id, SEL, id, id) = (void *)method_getImplementation(add);
  method_setImplementation(add, imp_implementationWithBlock(^(CALayer *self, CAAnimation *animation, NSString *key) {
    id owner = animation.delegate;
    if ([owner isKindOfClass:state]) {
      IPLedger *ledger = ledgerOf(owner);
      id view = self.delegate;
      UIWindow *window = [view isKindOfClass:UIView.class] ? ((UIView *)view).window : nil;
      NSMutableDictionary *entry = [NSMutableDictionary dictionary];
      entry[@"at"] = now();
      entry[@"did"] = @"add";
      entry[@"key"] = key ?: @"nil";
      entry[@"duration"] = @(animation.duration);
      entry[@"view"] = NSStringFromClass(view ? [view class] : [self class]);
      entry[@"window"] = window ? NSStringFromClass([window class]) : @"none";
      BOOL first = YES;
      for (NSDictionary *seen in ledger->history) first = first && !seen[@"stack"];
      if (first) {
        void *frames[32];
        int count = backtrace(frames, 32);
        entry[@"stack"] = [NSData dataWithBytes:frames length:(NSUInteger)count * sizeof(void *)];
      }
      [ledger note:entry];
    }
    oldAdd(self, @selector(addAnimation:forKey:), animation, key);
  }));
}

static void watch(void) {
  static BOOL last, reported;
  static CFTimeInterval since;
  BOOL known, busy = xctestBusy(&known);
  CFTimeInterval time = CACurrentMediaTime();
  if (busy != last) {
    if (busy) since = time;
    if (!busy && reported) emit(@{@"event" : @"cleared", @"after" : @(time - since)});
    last = busy;
    reported = NO;
  }
  if (busy && !reported && time - since > 3) {
    reported = YES;
    NSMutableArray *open = [NSMutableArray array];
    for (IPLedger *ledger in ledgers)
      if (ledger->open > 0) [open addObject:@{@"open" : @(ledger->open), @"age" : @(time - ledger->first), @"history" : readable(ledger->history)}];
    emit(@{@"event" : @"stuck", @"live" : @(liveOpen), @"phantom" : @(phantom), @"starts" : @(starts), @"stops" : @(stops), @"repaired" : @(repaired), @"states" : open});
  }
}

static void listen(NSString *name, NSString *label) {
  [NSNotificationCenter.defaultCenter addObserverForName:name object:nil queue:nil usingBlock:^(NSNotification *note) {
    emit(@{@"event" : label, @"live" : @(liveOpen), @"busy" : @(xctestBusy(NULL))});
  }];
}

static void animationsOff(void) {
  Method setter = class_getClassMethod(UIView.class, @selector(setAnimationsEnabled:));
  [UIView setAnimationsEnabled:NO];
  method_setImplementation(setter, imp_implementationWithBlock(^(id self, BOOL enabled){}));
  emit(@{@"event" : @"animations", @"enabled" : @(UIView.areAnimationsEnabled)});
}

__attribute__((constructor)) static void load(void) {
  @autoreleasepool {
    NSString *mode = NSProcessInfo.processInfo.environment[@"YEBISU_IDLE_PILOT_MODE"] ?: @"";
    NSString *path = [NSHomeDirectory() stringByAppendingPathComponent:@"Documents/idle-pilot.jsonl"];
    if (![NSFileManager.defaultManager fileExistsAtPath:path]) [NSFileManager.defaultManager createFileAtPath:path contents:nil attributes:nil];
    out = [NSFileHandle fileHandleForWritingAtPath:path];
    [out seekToEndReturningOffset:nil error:nil];
    origin = CACurrentMediaTime();
    balance = [mode isEqual:@"balance"];
    emit(@{@"event" : @"load", @"mode" : mode});
    if (balance || [mode isEqual:@"trace"]) {
      hookStates();
      listen(@"_UIDeviceHardwareKeyboardAvailabilityDidChangeNotification", @"hardware-keyboard");
      listen(UIKeyboardWillShowNotification, @"keyboard-will-show");
      listen(UIKeyboardDidShowNotification, @"keyboard-did-show");
      listen(UIKeyboardWillHideNotification, @"keyboard-will-hide");
      listen(UIKeyboardDidHideNotification, @"keyboard-did-hide");
      dispatch_async(dispatch_get_main_queue(), ^{
        [NSTimer scheduledTimerWithTimeInterval:1 repeats:YES block:^(NSTimer *timer) { watch(); }];
      });
    }
    if ([mode isEqual:@"noanim"])
      [NSNotificationCenter.defaultCenter addObserverForName:UIApplicationDidFinishLaunchingNotification object:nil queue:nil
                                                  usingBlock:^(NSNotification *note) { animationsOff(); }];
    if ([mode isEqual:@"leak"])
      dispatch_async(dispatch_get_main_queue(), ^{
        __block int waited = 0;
        [NSTimer scheduledTimerWithTimeInterval:1 repeats:YES block:^(NSTimer *timer) {
          if (++waited < 14 || !NSClassFromString(@"XCTAnimationsIdleNotifier")) return;
          [timer invalidate];
          BOOL before = xctestBusy(NULL);
          tellXCTest(@"animationDidStart");
          emit(@{@"event" : @"leaked", @"before" : @(before), @"after" : @(xctestBusy(NULL))});
        }];
      });
  }
}
