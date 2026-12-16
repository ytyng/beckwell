// OS の通知を出す。呼び出し側は `notify.rs`。
//
// tauri-plugin-notification を使わないのは、macOS では非推奨の NSUserNotification で出し、アプリが前面に
// いる間はバナーが出ないため。コマンドラインからの要求はウィンドウを前面に出すので、ちょうどそれに当たる。

#import <Foundation/Foundation.h>
#import <UserNotifications/UserNotifications.h>

// 前面にいる時の表示の選択肢 (Banner / List) は macOS 11 から。それより前では無視されるだけなので分岐しない
// (@available は compiler-rt の関数を要求し、rustc のリンクでは見つからないことがある)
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
    // OS のキューから呼ばれるので、beckwell_notify の @try は効かない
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

// どのスレッドから呼んでもよい。初回は OS が通知の許可を尋ね、許可されてから出す
void beckwell_notify(const char *title_utf8, const char *body_utf8) {
    @autoreleasepool {
        // 例外が Rust のフレームに届くと abort するので、全体を囲む
        @try {
            // .app の外の実行ファイル (pnpm tauri dev) では currentNotificationCenter が例外を投げる
            if (![[[NSBundle mainBundle] bundlePath] hasSuffix:@".app"]) {
                NSLog(@"Beckwell: notifications need the .app bundle");
                return;
            }
            NSString *title = [NSString stringWithUTF8String:title_utf8];
            NSString *body = [NSString stringWithUTF8String:body_utf8];
            UNUserNotificationCenter *center = [UNUserNotificationCenter currentNotificationCenter];
            // center は delegate を保持しないので、放さずに持ち続ける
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
