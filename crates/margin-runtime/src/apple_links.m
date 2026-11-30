// The links the system opens this app with: a URL in one of its schemes, or
// a Universal Link (an https link on one of its associated domains). Each
// goes to Rust as text (`margin_open_url`, in `opened.rs`).
//
// winit installs no application delegate, so this one is the app's.
#import <Foundation/Foundation.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#endif

extern void margin_open_url(const char *url);

static void open_url(NSURL *url) {
    const char *text = url.absoluteString.UTF8String;
    if (text) margin_open_url(text);
}

static BOOL continue_activity(NSUserActivity *activity) {
    if (![activity.activityType isEqualToString:NSUserActivityTypeBrowsingWeb] || !activity.webpageURL) return NO;
    open_url(activity.webpageURL);
    return YES;
}

#if TARGET_OS_IPHONE
@interface MarginLinks : NSObject <UIApplicationDelegate>
@end

@implementation MarginLinks
- (BOOL)application:(UIApplication *)app
            openURL:(NSURL *)url
            options:(NSDictionary<UIApplicationOpenURLOptionsKey, id> *)options {
    open_url(url);
    return YES;
}

- (BOOL)application:(UIApplication *)app
    continueUserActivity:(NSUserActivity *)activity
      restorationHandler:(void (^)(NSArray<id<UIUserActivityRestoring>> *))handler {
    return continue_activity(activity);
}
@end
#else
@interface MarginLinks : NSObject <NSApplicationDelegate>
@end

@implementation MarginLinks
- (void)application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls {
    for (NSURL *url in urls) open_url(url);
}

- (BOOL)application:(NSApplication *)app
    continueUserActivity:(NSUserActivity *)activity
      restorationHandler:(void (^)(NSArray<id<NSUserActivityRestoring>> *))handler {
    return continue_activity(activity);
}

- (BOOL)applicationSupportsSecureRestorableState:(NSApplication *)app {
    return YES;
}
@end
#endif

// The application keeps its delegate weakly.
static MarginLinks *links;

void margin_install_links(void) {
    links = [MarginLinks new];
#if TARGET_OS_IPHONE
    // UIApplicationMain, in winit's run, creates the application. It hands a
    // delegate the link it launched with after launching, so one given
    // the application as it finishes launching still receives that link.
    [NSNotificationCenter.defaultCenter addObserverForName:UIApplicationDidFinishLaunchingNotification
                                                    object:nil
                                                     queue:nil
                                                usingBlock:^(__unused NSNotification *note) {
                                                    UIApplication.sharedApplication.delegate = links;
                                                }];
#else
    // After winit's event loop exists: it creates the application.
    NSApplication.sharedApplication.delegate = links;
#endif
}

#if !TARGET_OS_IPHONE
bool margin_macos_system_is_dark(void) {
    // Only query AppKit on the main thread once NSApp exists (headless tests have neither).
    if (!NSThread.isMainThread || !NSApp) return false;
    NSAppearance *appearance = NSApp.effectiveAppearance;
    NSAppearanceName match = [appearance bestMatchFromAppearancesWithNames:@[
        NSAppearanceNameAqua, NSAppearanceNameDarkAqua
    ]];
    return [match isEqualToString:NSAppearanceNameDarkAqua];
}
#endif
