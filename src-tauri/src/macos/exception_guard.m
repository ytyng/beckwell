// Catches Objective-C exceptions that AppKit throws while handling an event. The caller is
// `crash_log.rs`.
//
// tao overrides -sendEvent: of TaoApp (a subclass of NSApplication) and TaoWindow (a subclass of
// NSWindow) with Rust `extern "C"` functions and calls [super sendEvent:] from inside them. In an
// ordinary Cocoa app, an NSException that AppKit throws while handling an event is caught and just
// reported by -[NSApplication run], but Rust aborts as soon as it tries to cross tao's Rust frames
// ("panic in a function that cannot unwind").
//
// We replace the implementations of NSApplication and NSWindow themselves, where tao's super calls
// land, and catch the exception here before it reaches the Rust frames. After catching it we log it
// and keep the event loop going. NSWindow is wrapped too because TaoWindow's -sendEvent: and the
// path where TaoApp sends a keyUp with Cmd directly to the window with [keyWindow sendEvent:] don't
// go through NSApplication's -sendEvent:.
//
// What can't be caught is an exception thrown by AppKit called from a method tao registered with
// `extern "C"` partway down (TaoView's -keyDown: / -insertText: and delegates). It aborts in that
// frame. Methods from objc2's define_class! (wry's WryWebView, muda's menu items) are
// `extern "C-unwind"`, and release uses panic = "unwind", so the exception passes through them and
// reaches here.
//
// It is written in Objective-C rather than with objc2::exception::catch so that it can catch even
// with panic = "abort". catch calls the closure through a Rust trampoline, so an abort build aborts
// there.

#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static IMP original_app_send_event = NULL;
static IMP original_window_send_event = NULL;
static char *log_path = NULL;

// Rewrite once it gets larger than this (so exceptions that are thrown repeatedly without crashing
// don't fill the disk)
static const unsigned long long LOG_LIMIT_BYTES = 1024 * 1024;

static void report(NSString *where, NSString *name, NSString *reason, NSArray *symbols) {
    NSString *version =
        [[NSBundle mainBundle] objectForInfoDictionaryKey:@"CFBundleShortVersionString"] ?: @"?";
    NSString *entry = [NSString
        stringWithFormat:@"%@ Beckwell %@: uncaught %@ in -[%@ sendEvent:]: %@\n%@\n\n", [NSDate date],
                         version, name, where, reason, [symbols componentsJoinedByString:@"\n"]];
    // -reportException: is not used. It crashes there when NSApplicationCrashOnExceptions is
    // enabled
    NSLog(@"%@", entry);

    if (log_path == NULL) {
        return;
    }
    @try {
        NSString *dir = [[NSString stringWithUTF8String:log_path] stringByDeletingLastPathComponent];
        [[NSFileManager defaultManager] createDirectoryAtPath:dir
                                  withIntermediateDirectories:YES
                                                   attributes:nil
                                                        error:NULL];
        // NSFileManager's createFileAtPath: is not used because it replaces via a temporary file
        // (some environments can't place one)
        struct stat st;
        bool too_large = stat(log_path, &st) == 0 && (unsigned long long)st.st_size > LOG_LIMIT_BYTES;
        int fd = open(log_path, O_WRONLY | O_CREAT | O_CLOEXEC | (too_large ? O_TRUNC : O_APPEND), 0644);
        if (fd < 0) {
            return;
        }
        const char *bytes = [entry UTF8String];
        size_t left = strlen(bytes);
        while (left > 0) {
            ssize_t written = write(fd, bytes, left);
            if (written < 0) {
                if (errno == EINTR) {
                    continue;
                }
                break;
            }
            bytes += written;
            left -= (size_t)written;
        }
        close(fd);
    } @catch (id ignored) {
        // Failing to write the log does not stop the event loop
    }
}

static void call_guarded(NSString *where, IMP original, id self, SEL cmd, NSEvent *event) {
    @try {
        ((void (*)(id, SEL, NSEvent *))original)(self, cmd, event);
    } @catch (NSException *exception) {
        report(where, [exception name], [exception reason], [exception callStackSymbols]);
    } @catch (id other) {
        report(where, NSStringFromClass([other class]), [other description], [NSThread callStackSymbols]);
    }
}

static void guarded_app_send_event(id self, SEL cmd, NSEvent *event) {
    call_guarded(@"NSApplication", original_app_send_event, self, cmd, event);
}

static void guarded_window_send_event(id self, SEL cmd, NSEvent *event) {
    call_guarded(@"NSWindow", original_window_send_event, self, cmd, event);
}

static bool replace(Class cls, IMP *original, IMP guarded) {
    if (*original != NULL) {
        return true;
    }
    Method method = class_getInstanceMethod(cls, @selector(sendEvent:));
    if (method == NULL) {
        return false;
    }
    *original = method_setImplementation(method, guarded);
    return *original != NULL;
}

// Call once from the main thread at startup. Does nothing the second time or later. If log_file is
// NULL, output goes to NSLog only
bool beckwell_guard_send_event(const char *log_file) {
    if (log_file != NULL && log_path == NULL) {
        log_path = strdup(log_file);
    }
    bool app = replace([NSApplication class], &original_app_send_event, (IMP)guarded_app_send_event);
    bool window = replace([NSWindow class], &original_window_send_event, (IMP)guarded_window_send_event);
    return app && window;
}
