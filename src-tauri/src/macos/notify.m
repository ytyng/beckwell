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

// The chat tab a notification belongs to, and the run of the app that showed it. Tab IDs start over on
// each launch, and notifications stay in Notification Center after the app quits
static NSString *const kTabKey = @"beckwellTab";
static NSString *const kRunKey = @"beckwellRun";
static NSString *currentRun = nil;
static void (*clickHandler)(int64_t tab_id) = NULL;

@interface BeckwellNotificationDelegate : NSObject <UNUserNotificationCenterDelegate>
@end

@implementation BeckwellNotificationDelegate
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))completionHandler {
    completionHandler(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList |
                      UNNotificationPresentationOptionSound);
}

// Clicked. The OS brings the app to the front by itself; only the tab has to be opened here
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
    didReceiveNotificationResponse:(UNNotificationResponse *)response
             withCompletionHandler:(void (^)(void))completionHandler {
    if ([response.actionIdentifier isEqualToString:UNNotificationDefaultActionIdentifier]) {
        NSDictionary *info = response.notification.request.content.userInfo;
        NSNumber *tab = info[kTabKey];
        if (tab != nil && clickHandler != NULL && [info[kRunKey] isEqual:currentRun]) {
            clickHandler([tab longLongValue]);
        }
    }
    completionHandler();
}
@end

static void deliver(UNUserNotificationCenter *center, NSString *title, NSString *body, int64_t tab_id) {
    // Called from an OS queue, so beckwell_notify's @try doesn't apply
    @try {
        UNMutableNotificationContent *content = [[[UNMutableNotificationContent alloc] init] autorelease];
        content.title = title;
        content.body = body;
        content.sound = [UNNotificationSound defaultSound];
        NSString *identifier = [[NSUUID UUID] UUIDString];
        if (tab_id >= 0) {
            content.userInfo = @{kTabKey : @(tab_id), kRunKey : currentRun};
            // One per tab: a newer one replaces it, so a tab's old states do not pile up
            identifier = [NSString stringWithFormat:@"%@-%lld", currentRun, (long long)tab_id];
        }
        UNNotificationRequest *request =
            [UNNotificationRequest requestWithIdentifier:identifier content:content trigger:nil];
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
// shown once permitted. tab_id is the chat tab passed to on_click when it is clicked (negative: none)
void beckwell_notify(const char *title_utf8, const char *body_utf8, int64_t tab_id, void (*on_click)(int64_t)) {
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
              currentRun = [[[NSUUID UUID] UUIDString] copy];
              clickHandler = on_click;
              delegate = [[BeckwellNotificationDelegate alloc] init];
            });
            center.delegate = delegate;
            [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound
                                  completionHandler:^(BOOL granted, NSError *error) {
                                    if (granted) {
                                        deliver(center, title, body, tab_id);
                                    } else {
                                        NSLog(@"Beckwell: notifications are not allowed: %@", error);
                                    }
                                  }];
        } @catch (NSException *exception) {
            NSLog(@"Beckwell: could not show the notification: %@", exception);
        }
    }
}
