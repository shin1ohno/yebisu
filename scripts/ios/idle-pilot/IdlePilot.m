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
#import <math.h>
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

static NSNumber *now(void) { return @(round((CACurrentMediaTime() - origin) * 1000) / 1000); }

// One CAAnimation of a state. Core Animation calls the state back with the layer's own copy, so a start
// and its stop carry the same object, and one stop ends it however often its start was reported.
@interface IPAnimation : NSObject {
 @public
  int starts, stops;
  NSMutableDictionary *facts;
  NSData *stack;
}
@end
@implementation IPAnimation
- (instancetype)init {
  self = [super init];
  facts = [NSMutableDictionary dictionary];
  return self;
}
- (int)open { return MAX(0, starts - stops); }
- (NSDictionary *)readable {
  NSMutableDictionary *copy = [facts mutableCopy];
  copy[@"starts"] = @(starts);
  copy[@"stops"] = @(stops);
  if (stack) {
    int count = (int)(stack.length / sizeof(void *));
    char **names = backtrace_symbols(stack.bytes, count);
    NSMutableArray *lines = [NSMutableArray array];
    for (int i = 2; names && i < count; i++) {
      NSString *name = @(names[i]);
      NSRange at = [name rangeOfString:@" 0x"];
      NSString *tail = at.location == NSNotFound ? name : [name substringFromIndex:MIN(at.location + 20, name.length)];
      [lines addObject:[tail stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet]];
    }
    free(names);
    copy[@"stack"] = lines;
  }
  return copy;
}
@end

static void stateFreed(NSArray<IPAnimation *> *animations);

@interface IPLedger : NSObject {
 @public
  CFTimeInterval first;
  NSMutableDictionary<NSString *, IPAnimation *> *animations;
}
@end
@implementation IPLedger
- (instancetype)init {
  self = [super init];
  first = CACurrentMediaTime();
  animations = [NSMutableDictionary dictionary];
  return self;
}
- (NSArray<IPAnimation *> *)unfinished {
  NSMutableArray *result = [NSMutableArray array];
  for (IPAnimation *animation in animations.allValues)
    if (animation.open > 0) [result addObject:animation];
  return result;
}
- (void)dealloc {
  NSArray *left = [self unfinished];
  if (left.count) dispatch_async(dispatch_get_main_queue(), ^{ stateFreed(left); });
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

static NSString *pointer(id object) { return [NSString stringWithFormat:@"%p", object]; }

static NSString *keyOf(CAAnimation *animation) {
  return [animation isKindOfClass:CAPropertyAnimation.class] ? ((CAPropertyAnimation *)animation).keyPath ?: @"?"
                                                              : NSStringFromClass(animation.class) ?: @"nil";
}

static NSArray *readable(NSArray<IPAnimation *> *animations) {
  NSMutableArray *result = [NSMutableArray array];
  for (IPAnimation *animation in animations) [result addObject:[animation readable]];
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

// These starts can no longer stop: XCTest may still be counting them.
static void lost(NSString *why, NSArray<IPAnimation *> *animations) {
  int open = 0;
  for (IPAnimation *animation in animations) open += animation.open;
  if (!open) return;
  liveOpen -= open;
  phantom += open;
  emit(@{@"event" : why, @"open" : @(open), @"live" : @(liveOpen), @"phantom" : @(phantom), @"busy" : @(xctestBusy(NULL)), @"animations" : readable(animations)});
  for (IPAnimation *animation in animations) animation->stops = animation->starts;
  dispatch_async(dispatch_get_main_queue(), ^{ flush(); });
}

static void stateFreed(NSArray<IPAnimation *> *animations) { lost(@"freed-open", animations); }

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
    NSString *name = pointer(animation);
    IPAnimation *entry = ledger->animations[name];
    if (!entry || (entry->starts > 0 && entry.open == 0)) {  // new, or a freed animation's address used again
      entry = [IPAnimation new];
      entry->facts[@"key"] = keyOf(animation);
      ledger->animations[name] = entry;
    }
    entry->starts++;
    entry->facts[entry->starts == 1 ? @"started" : @"started_again"] = now();
    liveOpen++;
    starts++;
    oldStart(self, NSSelectorFromString(@"animationDidStart:"), animation);
  }));
  void (*oldStop)(id, SEL, id, BOOL) = (void *)method_getImplementation(stop);
  method_setImplementation(stop, imp_implementationWithBlock(^(id self, CAAnimation *animation, BOOL finished) {
    IPLedger *ledger = objc_getAssociatedObject(self, &ledgerKey);
    IPAnimation *entry = ledger ? ledger->animations[pointer(animation)] : nil;
    stops++;
    if (entry && entry.open > 0) {
      entry->stops++;
      entry->facts[@"stopped"] = now();
      entry->facts[@"finished"] = @(finished);
      liveOpen--;
      // A second start of the same animation: give its stop a second to arrive.
      if (entry.open > 0)
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), dispatch_get_main_queue(), ^{ lost(@"double-start", @[ entry ]); });
    }
    oldStop(self, NSSelectorFromString(@"animationDidStop:finished:"), animation, finished);
    if (liveOpen == 0 && phantom > 0) dispatch_async(dispatch_get_main_queue(), ^{ flush(); });
  }));
  void (*oldAdd)(id, SEL, id, id) = (void *)method_getImplementation(add);
  method_setImplementation(add, imp_implementationWithBlock(^(CALayer *self, CAAnimation *animation, NSString *key) {
    id owner = animation.delegate;
    oldAdd(self, @selector(addAnimation:forKey:), animation, key);
    if (!key || ![owner isKindOfClass:state]) return;
    CAAnimation *copy = [self animationForKey:key];
    if (!copy) return;
    id view = self.delegate;
    UIWindow *window = [view isKindOfClass:UIView.class] ? ((UIView *)view).window : nil;
    IPAnimation *entry = [IPAnimation new];
    entry->facts[@"added"] = now();
    entry->facts[@"key"] = key;
    entry->facts[@"duration"] = @(isfinite(copy.duration) ? copy.duration : -1);
    entry->facts[@"view"] = NSStringFromClass(view ? [view class] : [self class]);
    entry->facts[@"window"] = window ? NSStringFromClass([window class]) : @"none";
    void *frames[40];
    int count = backtrace(frames, 40);
    entry->stack = [NSData dataWithBytes:frames length:(NSUInteger)count * sizeof(void *)];
    IPLedger *ledger = ledgerOf(owner);
    IPAnimation *seen = ledger->animations[pointer(copy)];
    if (!seen || seen.open == 0) ledger->animations[pointer(copy)] = entry;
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
      if ([ledger unfinished].count) [open addObject:@{@"age" : @(time - ledger->first), @"animations" : readable([ledger unfinished])}];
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
          if (++waited < 25 || !NSClassFromString(@"XCTAnimationsIdleNotifier")) return;
          [timer invalidate];
          BOOL before = xctestBusy(NULL);
          tellXCTest(@"animationDidStart");
          emit(@{@"event" : @"leaked", @"before" : @(before), @"after" : @(xctestBusy(NULL))});
        }];
      });
  }
}
