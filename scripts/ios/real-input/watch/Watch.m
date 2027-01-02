// Loaded into the Simulator app by run.py, any build of it: it writes down every key press and every call between UIKit
// and the view that has the keyboard, in order and with times, and changes nothing. Documents/real-input-watch.jsonl
// has one JSON object per line; callbacks.py prints them for people.
//
//   t      milliseconds of the system clock         in     the watched calls this one happened inside of
//   late   how long a press waited, in milliseconds string what UIKit typed or marked
//
// `to UIKit` is a press that the view handed on; `asked` is UIKit's question whether text is marked. The text is that of the scenarios. This file is part of no app that is given to anybody.
#import <QuartzCore/QuartzCore.h>
#import <UIKit/UIKit.h>
#import <fcntl.h>
#import <objc/runtime.h>

static NSFileHandle *file;
static NSMutableArray<NSString *> *inside;
static NSMutableSet<NSString *> *known;

static void note(NSString *event, NSDictionary *more) {
  NSMutableDictionary *line = [@{@"t" : @(round(CACurrentMediaTime() * 10000) / 10), @"event" : event} mutableCopy];
  if (NSThread.isMainThread) line[@"in"] = [inside componentsJoinedByString:@">"];
  else line[@"thread"] = @"other";
  [line addEntriesFromDictionary:more];
  NSData *data = [NSJSONSerialization dataWithJSONObject:line options:NSJSONWritingSortedKeys error:nil];
  if (!data) return;
  NSMutableData *whole = [data mutableCopy];
  [whole appendBytes:"\n" length:1];
  [file writeData:whole error:nil];
}

static NSDictionary *keys(NSSet<UIPress *> *presses, UIPressesEvent *event);

/// Writes `event`, then runs `body` with its name on the stack.
static void through(NSString *event, NSDictionary *more, void (^body)(void)) {
  note(event, more);
  if (!NSThread.isMainThread) {
    body();
    return;
  }
  [inside addObject:event];
  body();
  [inside removeLastObject];
}

/// Puts `make(what was there)` in the place of a method, also of an inherited one, for this class only.
static void wrap(Class type, SEL name, id (^make)(IMP old)) {
  Method method = class_getInstanceMethod(type, name);
  if (!method) return;
  IMP fresh = imp_implementationWithBlock(make(method_getImplementation(method)));
  if (!class_addMethod(type, name, fresh, method_getTypeEncoding(method))) method_setImplementation(method, fresh);
}

/// UIKit's question whether text is marked. Written after the app's own lines about it (real_input.rs).
static void watchMarked(Class type) {
  SEL name = @selector(markedTextRange);
  wrap(type, name, ^id(IMP old) {
    return ^id(id me) {
      UITextRange *range = ((id (*)(id, SEL))old)(me, name);
      note(@"asked", @{@"marked" : @(range != nil)});
      return range;
    };
  });
}

/// The view hands a press to UIKit by calling its superclass, whose own method is watched for that.
static void watchHandedOn(Class type) {
  SEL name = @selector(pressesBegan:withEvent:);
  Class above = class_getSuperclass(type);
  wrap(above, name, ^id(IMP old) {
    return ^(id me, NSSet<UIPress *> *presses, UIPressesEvent *source) {
      if (object_getClass(me) != type) {
        ((void (*)(id, SEL, id, id))old)(me, name, presses, source);
        return;
      }
      through(@"to UIKit", keys(presses, source), ^{ ((void (*)(id, SEL, id, id))old)(me, name, presses, source); });
    };
  });
}

/// A method that takes nothing.
static void watchPlain(Class type, SEL name, NSString *event) {
  wrap(type, name, ^id(IMP old) {
    return ^(id me) { through(event, @{}, ^{ ((void (*)(id, SEL))old)(me, name); }); };
  });
}

/// A method that takes one object.
static void watch(Class type, SEL name, NSString *event, NSDictionary * (^describe)(id argument)) {
  wrap(type, name, ^id(IMP old) {
    return ^(id me, id argument) {
      through(event, describe ? describe(argument) : @{}, ^{ ((void (*)(id, SEL, id))old)(me, name, argument); });
    };
  });
}

static NSDictionary *text(id value) {
  if ([value isKindOfClass:NSAttributedString.class]) value = [value string];
  return @{@"string" : [value isKindOfClass:NSString.class] ? value : NSNull.null};
}

static NSDictionary *keys(NSSet<UIPress *> *presses, UIPressesEvent *event) {
  NSMutableArray *found = [NSMutableArray array];
  for (UIPress *press in presses) {
    if (!press.key) continue;
    [found addObject:@{
      @"usage" : @(press.key.keyCode), @"characters" : press.key.characters ?: @"",
      @"modifiers" : @(press.key.modifierFlags),
    }];
  }
  return @{@"keys" : found, @"late" : @(round((CACurrentMediaTime() - event.timestamp) * 1000))};
}

static void watchPresses(Class type, SEL name, NSString *event) {
  wrap(type, name, ^id(IMP old) {
    return ^(id me, NSSet<UIPress *> *presses, UIPressesEvent *source) {
      through(event, keys(presses, source), ^{ ((void (*)(id, SEL, id, id))old)(me, name, presses, source); });
    };
  });
}

/// The object UIKit gave the view: what the app tells it is how UIKit hears that the text changed.
static void watchDelegate(id delegate) {
  NSString *name = NSStringFromClass([delegate class]);
  if (!delegate || [known containsObject:name]) return;
  [known addObject:name];
  Class type = object_getClass(delegate);
  watch(type, @selector(textWillChange:), @"told:textWillChange", nil);
  watch(type, @selector(textDidChange:), @"told:textDidChange", nil);
  watch(type, @selector(selectionWillChange:), @"told:selectionWillChange", nil);
  watch(type, @selector(selectionDidChange:), @"told:selectionDidChange", nil);
}

static void watchView(id view) {
  NSString *name = NSStringFromClass([view class]);
  if (![view conformsToProtocol:@protocol(UITextInput)] || [known containsObject:name]) return;
  [known addObject:name];
  Class type = object_getClass(view);
  watch(type, @selector(insertText:), @"insertText", ^(id value) { return text(value); });
  watchPlain(type, @selector(unmarkText), @"unmarkText");
  watchPlain(type, @selector(deleteBackward), @"deleteBackward");
  watch(type, @selector(setSelectedTextRange:), @"setSelectedTextRange", nil);
  watch(type, @selector(setInputDelegate:), @"setInputDelegate", ^(id delegate) {
    watchDelegate(delegate);
    return @{@"delegate" : delegate ? NSStringFromClass([delegate class]) : NSNull.null};
  });
  for (NSString *method in @[ @"setMarkedText:selectedRange:", @"setAttributedMarkedText:selectedRange:" ]) {
    SEL marked = NSSelectorFromString(method);
    wrap(type, marked, ^id(IMP old) {
      return ^(id me, id value, NSRange range) {
        through(@"setMarkedText", text(value), ^{ ((void (*)(id, SEL, id, NSRange))old)(me, marked, value, range); });
      };
    });
  }
  wrap(type, @selector(replaceRange:withText:), ^id(IMP old) {
    return ^(id me, UITextRange *range, NSString *value) {
      through(@"replaceRange", text(value), ^{
        ((void (*)(id, SEL, id, id))old)(me, @selector(replaceRange:withText:), range, value);
      });
    };
  });
  watchHandedOn(type);
  watchMarked(type);
  watchPresses(type, @selector(pressesBegan:withEvent:), @"down");
  watchPresses(type, @selector(pressesEnded:withEvent:), @"up");
  watchPresses(type, @selector(pressesCancelled:withEvent:), @"cancelled");
}

__attribute__((constructor)) static void start(void) {
  @autoreleasepool {
    NSString *path = [NSHomeDirectory() stringByAppendingPathComponent:@"Documents/real-input-watch.jsonl"];
    [NSFileManager.defaultManager createDirectoryAtPath:path.stringByDeletingLastPathComponent
                            withIntermediateDirectories:YES attributes:nil error:nil];
    // The app appends lines of its own.
    int descriptor = open(path.fileSystemRepresentation, O_WRONLY | O_CREAT | O_TRUNC | O_APPEND, 0644);
    file = [[NSFileHandle alloc] initWithFileDescriptor:descriptor closeOnDealloc:YES];
    inside = [NSMutableArray array];
    known = [NSMutableSet set];
    SEL become = @selector(becomeFirstResponder), resign = @selector(resignFirstResponder);
    wrap(UIResponder.class, become, ^id(IMP old) {
      return ^BOOL(id me) {
        watchView(me);
        note(@"becomeFirstResponder", @{@"view" : NSStringFromClass([me class])});
        return ((BOOL(*)(id, SEL))old)(me, become);
      };
    });
    wrap(UIResponder.class, resign, ^id(IMP old) {
      return ^BOOL(id me) {
        note(@"resignFirstResponder", @{@"view" : NSStringFromClass([me class])});
        return ((BOOL(*)(id, SEL))old)(me, resign);
      };
    });
    SEL send = @selector(sendEvent:);
    wrap(UIApplication.class, send, ^id(IMP old) {
      return ^(id me, UIEvent *event) {
        if (event.type == UIEventTypeTouches) {
          UITouch *touch = event.allTouches.anyObject;
          if (touch.phase == UITouchPhaseBegan || touch.phase == UITouchPhaseEnded) {
            CGPoint place = [touch locationInView:nil];
            note(touch.phase == UITouchPhaseBegan ? @"touch" : @"touch ended", @{@"x" : @(place.x), @"y" : @(place.y)});
          }
        }
        ((void (*)(id, SEL, id))old)(me, send, event);
      };
    });
    note(@"start", @{});
  }
}
