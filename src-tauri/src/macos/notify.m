// Shows OS notifications. The caller is `notify.rs`.
//
// tauri-plugin-notification is not used because on macOS it shows them with the deprecated
// NSUserNotification, and no banner appears while the app is in front. Requests from the command
// line bring the window to the front, so they hit exactly that case.

#import <Foundation/Foundation.h>
#import <UserNotifications/UserNotifications.h>

// The options for display while in front (Banner / List) are from macOS 11. Before that they are
// just ignored, so no branch (@available requires a compiler-rt function, which the rustc link may
// not find)
#pragma clang diagnostic ignored "-Wunguarded-availability-new"

@interface BeckwellNotificationDelegate : NSObject <UNUserNotificationCenterDelegate>
@end

@implementation BeckwellNotificationDelegate
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))completionHandler {
    completionHandler(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList |
                      UNNotificationPresentationOptionSound);
}
@end

static void deliver(UNUserNotificationCenter *center, NSString *title, NSString *body) {
    // Called from an OS queue, so beckwell_notify's @try doesn't apply
    @try {
        UNMutableNotificationContent *content = [[[UNMutableNotificationContent alloc] init] autorelease];
        content.title = title;
        content.body = body;
        content.sound = [UNNotificationSound defaultSound];
        UNNotificationRequest *request =
            [UNNotificationRequest requestWithIdentifier:[[NSUUID UUID] UUIDString] content:content trigger:nil];
        [center addNotificationRequest:request
                 withCompletionHandler:^(NSError *error) {
                   if (error != nil) {
                       NSLog(@"Beckwell: could not show the notification: %@", error);
                   }
                 }];
    } @catch (NSException *exception) {
        NSLog(@"Beckwell: could not show the notification: %@", exception);
    }
}

// May be called from any thread. The first time, the OS asks for notification permission, and it is
// shown once permitted
void beckwell_notify(const char *title_utf8, const char *body_utf8) {
    @autoreleasepool {
        // An exception reaching a Rust frame aborts, so wrap the whole thing
        @try {
            // For an executable outside a .app (pnpm tauri dev), currentNotificationCenter throws
            // an exception
            if (![[[NSBundle mainBundle] bundlePath] hasSuffix:@".app"]) {
                NSLog(@"Beckwell: notifications need the .app bundle");
                return;
            }
            NSString *title = [NSString stringWithUTF8String:title_utf8];
            NSString *body = [NSString stringWithUTF8String:body_utf8];
            UNUserNotificationCenter *center = [UNUserNotificationCenter currentNotificationCenter];
            // center doesn't retain its delegate, so keep holding it without releasing it
            static BeckwellNotificationDelegate *delegate = nil;
            static dispatch_once_t once;
            dispatch_once(&once, ^{
              delegate = [[BeckwellNotificationDelegate alloc] init];
            });
            center.delegate = delegate;
            [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound
                                  completionHandler:^(BOOL granted, NSError *error) {
                                    if (granted) {
                                        deliver(center, title, body);
                                    } else {
                                        NSLog(@"Beckwell: notifications are not allowed: %@", error);
                                    }
                                  }];
        } @catch (NSException *exception) {
            NSLog(@"Beckwell: could not show the notification: %@", exception);
        }
    }
}
