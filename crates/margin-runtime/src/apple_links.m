// The links the system opens this app with: a URL in one of its schemes, or
// a Universal Link (an https link on one of its associated domains). Each
// goes to Rust as text (`margin_open_url`, in `opened.rs`).
//
// On iOS the app runs in a scene, and the scene's delegate receives them. On
// macOS winit installs no application delegate, so this one is the app's.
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
extern void margin_ios_refresh_theme(void);

// The delegate of the app's one scene: each app's Dioxus.toml names it in
// UIApplicationSceneManifest. winit makes its window before any scene
// connects, so the delegate moves that window into the scene.
@interface MarginSceneDelegate : UIResponder <UIWindowSceneDelegate>
@property (strong, nonatomic) UIWindow *window;
@end

static __weak UIWindowScene *g_window_scene = nil;
static __weak UIWindow *g_app_window = nil;
static __weak MarginSceneDelegate *g_scene_delegate = nil;

static CGRect scene_bounds(UIWindowScene *scene) {
#if __IPHONE_OS_VERSION_MAX_ALLOWED >= 260000
    if (@available(iOS 26.0, *)) {
        return scene.effectiveGeometry.coordinateSpace.bounds;
    }
#endif
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    return scene.coordinateSpace.bounds;
#pragma clang diagnostic pop
}

// Shows winit's window in the scene once both exist; again only if it has
// left the scene or stopped being the key window.
static void attach_window_to_scene(void) {
    UIWindowScene *scene = g_window_scene;
    if (!scene) return;
    if (!g_app_window) {
        // winit creates WinitUIWindow with initWithFrame: during
        // UIApplicationDidFinishLaunchingNotification, before a scene connects.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        for (UIWindow *candidate in UIApplication.sharedApplication.windows) {
            if (!candidate.windowScene || candidate.windowScene == scene) {
                g_app_window = candidate;
                break;
            }
        }
#pragma clang diagnostic pop
    }
    UIWindow *window = g_app_window;
    if (!window || (window.windowScene == scene && window.isKeyWindow && !window.isHidden)) return;
    window.windowScene = scene;
    window.frame = scene_bounds(scene);
    g_scene_delegate.window = window;
    [window makeKeyAndVisible];
    [window setNeedsLayout];
    [window layoutIfNeeded];
    margin_ios_refresh_theme();
}

void margin_ios_register_window(UIWindow *window) {
    if (!window) return;
    g_app_window = window;
    attach_window_to_scene();
}

@implementation MarginSceneDelegate

- (void)scene:(UIScene *)scene
    willConnectToSession:(UISceneSession *)session
                 options:(UISceneConnectionOptions *)connectionOptions {
    // The manifest declares only the application role: a window scene.
    g_scene_delegate = self;
    g_window_scene = (UIWindowScene *)scene;
    attach_window_to_scene();
    // The link the app was launched with.
    [self scene:scene openURLContexts:connectionOptions.URLContexts];
    for (NSUserActivity *activity in connectionOptions.userActivities) {
        continue_activity(activity);
    }
}

- (void)sceneDidDisconnect:(UIScene *)scene {
    if (g_window_scene == scene) {
        g_window_scene = nil;
    }
    if (g_scene_delegate == self) {
        g_scene_delegate = nil;
    }
    self.window = nil;
}

- (void)scene:(UIScene *)scene openURLContexts:(NSSet<UIOpenURLContext *> *)URLContexts {
    for (UIOpenURLContext *context in URLContexts) open_url(context.URL);
}

- (void)scene:(UIScene *)scene continueUserActivity:(NSUserActivity *)userActivity {
    continue_activity(userActivity);
}

@end

void margin_install_links(void) {
    // Keep MarginSceneDelegate referenced so the linker cannot dead-strip the
    // class UIKit instantiates from Info.plist's UIApplicationSceneManifest.
    (void)[MarginSceneDelegate class];
}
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

// The application keeps its delegate weakly.
static MarginLinks *links;

void margin_install_links(void) {
    // After winit's event loop exists: it creates the application.
    links = [MarginLinks new];
    NSApplication.sharedApplication.delegate = links;
}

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
