// The Metal view remains the text responder. Its parent follows UIKit's keyboard
// guide and adds the standard edit actions to that responder chain.
#import <UIKit/UIKit.h>
#import <QuartzCore/CAMetalLayer.h>

typedef struct { bool field, editable, selected, canSelectAll; } MarginEditState;
extern MarginEditState margin_edit_state(void *context);
typedef struct { double x, top, bottom; } MarginEdge;
extern void margin_input_ready(void *context, void *host);
extern bool margin_begin_touch(void *context, double x, double y);
extern void margin_request_menu(void *context, double x, double y, uint8_t taps);
// Number of distinct endpoints. An insertion caret still anchors the paste menu.
extern uint8_t margin_selection_edges(void *context, MarginEdge *start, MarginEdge *end);
extern void margin_drag_selection(void *context, bool start, double x, double y);
extern void margin_edit_key(void *context, unsigned char key);
extern void margin_keyboard_settled(void *context);
extern void margin_drop_input(void *context);
extern void margin_ios_theme_changed(bool dark);
extern void margin_ios_register_window(UIWindow *window);

// Each grip has a finger-sized hit area around the dot. Its stem follows the
// actual line height, including when the two ends are on different lines.
@interface MarginSelectionHandle : UIView
@property(nonatomic) BOOL leading;
@property(nonatomic) CGFloat lineHeight;
@property(nonatomic) CGPoint caret;
- (void)placeAt:(MarginEdge)edge inView:(UIView *)surface;
@end

@implementation MarginSelectionHandle
- (void)placeAt:(MarginEdge)edge inView:(UIView *)surface {
    CGPoint top = [surface convertPoint:CGPointMake(edge.x + surface.safeAreaInsets.left,
        edge.top + surface.safeAreaInsets.top) toView:self.superview];
    CGFloat h = MAX(2, edge.bottom - edge.top);
    CGPoint caret = CGPointMake(top.x, top.y + h / 2);
    if (CGPointEqualToPoint(self.caret, caret) && self.lineHeight == h) return;
    self.caret = caret;
    self.lineHeight = h;
    self.frame = CGRectMake(top.x - 22, top.y - (self.leading ? 26 : 0), 44, h + 26);
    [self setNeedsDisplay];
}
- (void)drawRect:(CGRect)rect {
    [self.tintColor setFill];
    CGFloat stemY = self.leading ? 26 : 0;
    UIRectFill(CGRectMake(21, stemY, 2, self.lineHeight));
    CGFloat dotY = self.leading ? stemY - 9 : self.lineHeight - 1;
    [[UIBezierPath bezierPathWithOvalInRect:CGRectMake(17, dotY, 10, 10)] fill];
}
- (BOOL)pointInside:(CGPoint)point withEvent:(UIEvent *)event {
    CGFloat dotY = self.leading ? 22 : self.lineHeight + 4;
    return hypot(point.x - 22, point.y - dotY) <= 22;
}
@end

@interface MarginInputView : UIView <UIEditMenuInteractionDelegate, UIGestureRecognizerDelegate>
@property(nonatomic) void *context;
@property(nonatomic, weak) UIView *surface;
@property(nonatomic, strong) UIEditMenuInteraction *menu;
@property(nonatomic, strong) MarginSelectionHandle *startHandle;
@property(nonatomic, strong) MarginSelectionHandle *endHandle;
@property(nonatomic) CGPoint dragOffset;
@property(nonatomic) CGPoint menuPoint;
@property(nonatomic) CGRect menuRect;
@property(nonatomic) BOOL menuVisible;
@property(nonatomic) BOOL touchedText;
@property(nonatomic, strong) UITextLoupeSession *loupe API_AVAILABLE(ios(17.0));
@property(nonatomic) BOOL reopenAfterSelectAll;
@end

@implementation MarginInputView

static __weak MarginInputView *g_theme_host = nil;
static int g_theme_mode = 0; // 0 = system, 1 = light, 2 = dark
static bool g_theme_dark = false;

static bool ios_system_is_dark(UIView *view) {
    UITraitCollection *tc = view.window.windowScene.traitCollection;
    if (!tc) {
        for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
            if ([scene isKindOfClass:UIWindowScene.class]) {
                tc = ((UIWindowScene *)scene).traitCollection;
                break;
            }
        }
    }
    if (!tc) tc = UITraitCollection.currentTraitCollection;
    return tc.userInterfaceStyle == UIUserInterfaceStyleDark;
}

static void apply_ios_theme(MarginInputView *host) {
    if (!host) return;
    UIUserInterfaceStyle style = UIUserInterfaceStyleUnspecified;
    if (g_theme_mode == 1) style = UIUserInterfaceStyleLight;
    else if (g_theme_mode == 2) style = UIUserInterfaceStyleDark;
    if (host.window) host.window.overrideUserInterfaceStyle = style;
    host.overrideUserInterfaceStyle = style;
    // Match --page (#1b1a18 dark, #fcfbf8 light) behind safe areas and keyboard transitions.
    UIColor *bg = g_theme_dark
        ? [UIColor colorWithRed:27.0/255.0 green:26.0/255.0 blue:24.0/255.0 alpha:1.0]
        : [UIColor colorWithRed:252.0/255.0 green:251.0/255.0 blue:248.0/255.0 alpha:1.0];
    host.backgroundColor = bg;
    if (host.window) host.window.backgroundColor = bg;
    if (host.surface) host.surface.backgroundColor = bg;
}

// Applies the chosen theme, and tells Rust whether the system is dark.
static void refresh_theme(MarginInputView *host) {
    apply_ios_theme(host);
    margin_ios_theme_changed(ios_system_is_dark(host));
}

- (void)didMoveToWindow {
    [super didMoveToWindow];
    if (self.window) refresh_theme(self);
}

- (void)systemStyleDidChange {
    margin_ios_theme_changed(ios_system_is_dark(self));
}

- (void)layoutSubviews {
    [super layoutSubviews];
    // Skia updates the drawable's pixel size; its layer also needs the view's size in points.
    for (CALayer *layer in self.surface.layer.sublayers) {
        if ([layer isKindOfClass:CAMetalLayer.class] && !CGRectEqualToRect(layer.frame, self.surface.bounds)) {
            [CATransaction begin];
            [CATransaction setDisableActions:YES];
            layer.frame = self.surface.bounds;
            [CATransaction commit];
        }
    }
}

- (void)dealloc {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    if (_context) margin_drop_input(_context);
}

- (void)keyboardDidShow:(NSNotification *)notification {
    if (self.window.isKeyWindow) margin_keyboard_settled(_context);
}

- (BOOL)canBecomeFirstResponder { return YES; }

// UIKit asks on every key press and responder change; the commands never change.
- (NSArray<UIKeyCommand *> *)keyCommands {
    static NSArray<UIKeyCommand *> *commands;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSMutableArray *keys = [NSMutableArray array];
        for (NSString *key in @[@"a", @"x", @"c", @"v"]) {
            UIKeyCommand *command = [UIKeyCommand keyCommandWithInput:key
                modifierFlags:UIKeyModifierCommand action:@selector(editShortcut:)];
            command.wantsPriorityOverSystemBehavior = YES;
            [keys addObject:command];
        }
        commands = [keys copy];
    });
    return commands;
}

- (void)editShortcut:(UIKeyCommand *)command {
    if ([command.input isEqualToString:@"v"] && !UIPasteboard.generalPasteboard.hasStrings) return;
    margin_edit_key(_context, [command.input characterAtIndex:0]);
}
- (void)selectAll:(id)sender {
    self.reopenAfterSelectAll = YES;
    margin_edit_key(_context, 'a');
}
- (void)cut:(id)sender { margin_edit_key(_context, 'x'); }
- (void)copy:(id)sender { margin_edit_key(_context, 'c'); }
- (void)paste:(id)sender {
    if (UIPasteboard.generalPasteboard.hasStrings) margin_edit_key(_context, 'v');
}

- (BOOL)canPerformAction:(SEL)action withSender:(id)sender {
    if (action == @selector(editShortcut:) && [sender isKindOfClass:UIKeyCommand.class]) {
        NSString *key = [sender input];
        if ([key isEqualToString:@"a"]) action = @selector(selectAll:);
        if ([key isEqualToString:@"x"]) action = @selector(cut:);
        if ([key isEqualToString:@"c"]) action = @selector(copy:);
        if ([key isEqualToString:@"v"]) action = @selector(paste:);
    }
    if (action == @selector(cut:)) {
        MarginEditState state = margin_edit_state(_context);
        return state.editable && state.selected;
    }
    if (action == @selector(copy:)) return margin_edit_state(_context).selected;
    if (action == @selector(selectAll:)) return margin_edit_state(_context).canSelectAll;
    if (action == @selector(paste:)) return margin_edit_state(_context).editable && UIPasteboard.generalPasteboard.hasStrings;
    return [super canPerformAction:action withSender:sender];
}

- (BOOL)gestureRecognizer:(UIGestureRecognizer *)recognizer shouldReceiveTouch:(UITouch *)touch {
    if ([recognizer.view isKindOfClass:MarginSelectionHandle.class]) {
        MarginSelectionHandle *handle = (MarginSelectionHandle *)recognizer.view;
        CGPoint p = [touch locationInView:self];
        self.dragOffset = CGPointMake(handle.caret.x - p.x, handle.caret.y - p.y);
    } else if ([recognizer isKindOfClass:UILongPressGestureRecognizer.class]) {
        CGPoint p = [touch locationInView:self.surface];
        UIEdgeInsets insets = self.surface.safeAreaInsets;
        self.touchedText = margin_begin_touch(_context, p.x - insets.left, p.y - insets.top);
        self.startHandle.hidden = self.endHandle.hidden = YES;
        self.reopenAfterSelectAll = NO;
    }
    return YES;
}

- (void)trackLoupe:(UIGestureRecognizer *)gesture caretRect:(CGRect)rect {
    if (@available(iOS 17.0, *)) {
        CGPoint point = [gesture locationInView:self];
        if (gesture.state == UIGestureRecognizerStateBegan) {
            [self.loupe invalidate];
            self.loupe = [UITextLoupeSession beginLoupeSessionAtPoint:point fromSelectionWidgetView:nil inView:self];
        }
        if (gesture.state == UIGestureRecognizerStateBegan || gesture.state == UIGestureRecognizerStateChanged) {
            [self.loupe moveToPoint:point withCaretRect:rect trackingCaret:!CGRectIsNull(rect)];
        } else {
            [self.loupe invalidate];
            self.loupe = nil;
        }
    }
}

- (void)textGesture:(UIGestureRecognizer *)gesture {
    if (self.touchedText && [gesture isKindOfClass:UILongPressGestureRecognizer.class])
        [self trackLoupe:gesture caretRect:CGRectNull];
    if (gesture.state != UIGestureRecognizerStateEnded) return;
    CGPoint p = [gesture locationInView:self.surface];
    UIEdgeInsets insets = self.surface.safeAreaInsets;
    NSUInteger taps = [gesture isKindOfClass:UITapGestureRecognizer.class]
        ? ((UITapGestureRecognizer *)gesture).numberOfTapsRequired : 0;
    margin_request_menu(_context, p.x - insets.left, p.y - insets.top, (uint8_t)taps);
}

- (void)addTextGesture:(UIGestureRecognizer *)gesture {
    gesture.delegate = self;
    gesture.cancelsTouchesInView = NO;
    gesture.delaysTouchesBegan = NO;
    gesture.delaysTouchesEnded = NO;
    [self.surface addGestureRecognizer:gesture];
}

- (MarginSelectionHandle *)addHandle:(BOOL)leading {
    MarginSelectionHandle *handle = [MarginSelectionHandle new];
    handle.leading = leading;
    handle.hidden = YES;
    handle.opaque = NO;
    UIPanGestureRecognizer *pan = [[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(dragHandle:)];
    pan.delegate = self;
    [handle addGestureRecognizer:pan];
    [handle addGestureRecognizer:[[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(tapHandle:)]];
    [self addSubview:handle];
    return handle;
}

- (void)tapHandle:(UITapGestureRecognizer *)tap {
    [self presentMenuAt:((MarginSelectionHandle *)tap.view).caret];
}

- (void)updateHandles {
    MarginEdge a = {0}, b = {0};
    uint8_t endpoints = margin_selection_edges(_context, &a, &b);
    CGRect visible = [self.surface convertRect:UIEdgeInsetsInsetRect(self.surface.bounds,
        self.surface.safeAreaInsets) toView:self];
    CGPoint p = self.menuPoint;
    p.y = MIN(CGRectGetMaxY(visible) - 12, MAX(CGRectGetMinY(visible) + 12, p.y));
    CGRect rect = CGRectMake(p.x, p.y, 1, 1);
    BOOL startVisible = NO, endVisible = NO;
    if (endpoints) {
        [self.startHandle placeAt:a inView:self.surface];
        [self.endHandle placeAt:b inView:self.surface];
        startVisible = CGRectContainsPoint(visible, self.startHandle.caret);
        endVisible = CGRectContainsPoint(visible, self.endHandle.caret);
        if (startVisible || endVisible) {
            MarginSelectionHandle *anchor = startVisible ? self.startHandle : self.endHandle;
            CGFloat pad = endpoints == 2 ? 10 : 2;
            rect = CGRectMake(anchor.caret.x - 1, anchor.caret.y - anchor.lineHeight / 2 - pad,
                              2, anchor.lineHeight + 2 * pad);
        }
    }
    self.startHandle.hidden = endpoints < 2 || !startVisible;
    self.endHandle.hidden = endpoints < 2 || !endVisible;
    if (!CGRectEqualToRect(rect, self.menuRect)) {
        self.menuRect = rect;
        if (self.menuVisible) [self.menu updateVisibleMenuPositionAnimated:NO];
    }
}

- (void)presentMenuAt:(CGPoint)point {
    if (!self.window.isKeyWindow) return;
    self.menuPoint = point;
    [self updateHandles];
    if (!margin_edit_state(_context).editable) [self becomeFirstResponder];
    [self.menu presentEditMenuWithConfiguration:
        [UIEditMenuConfiguration configurationWithIdentifier:nil sourcePoint:point]];
}

- (CGRect)editMenuInteraction:(UIEditMenuInteraction *)interaction
   targetRectForConfiguration:(UIEditMenuConfiguration *)configuration {
    return self.menuRect;
}

- (void)editMenuInteraction:(UIEditMenuInteraction *)interaction
    willPresentMenuForConfiguration:(UIEditMenuConfiguration *)configuration
    animator:(id<UIEditMenuInteractionAnimating>)animator {
    self.menuVisible = YES;
}

- (void)editMenuInteraction:(UIEditMenuInteraction *)interaction
    willDismissMenuForConfiguration:(UIEditMenuConfiguration *)configuration
    animator:(id<UIEditMenuInteractionAnimating>)animator {
    self.menuVisible = NO;
    [animator addCompletion:^{
        if (!self.reopenAfterSelectAll) return;
        self.reopenAfterSelectAll = NO;
        if (margin_edit_state(self.context).selected) [self presentMenuAt:self.menuPoint];
    }];
}

- (void)dragHandle:(UIPanGestureRecognizer *)pan {
    MarginSelectionHandle *handle = (MarginSelectionHandle *)pan.view;
    CGPoint p = [pan locationInView:self];
    if (pan.state == UIGestureRecognizerStateBegan) [self.menu dismissMenu];
    if (pan.state == UIGestureRecognizerStateCancelled || pan.state == UIGestureRecognizerStateFailed) {
        [self trackLoupe:pan caretRect:CGRectNull];
        return;
    }
    CGPoint caret = [self convertPoint:CGPointMake(p.x + self.dragOffset.x, p.y + self.dragOffset.y)
        toView:self.surface];
    UIEdgeInsets insets = self.surface.safeAreaInsets;
    margin_drag_selection(_context, handle.leading, caret.x - insets.left, caret.y - insets.top);
    [self updateHandles];
    CGRect line = CGRectMake(handle.caret.x - 1, handle.caret.y - handle.lineHeight / 2, 2, handle.lineHeight);
    [self trackLoupe:pan caretRect:line];
    if (pan.state == UIGestureRecognizerStateEnded) [self presentMenuAt:handle.caret];
}
@end

void margin_show_menu(void *rawHost, double x, double y) {
    MarginInputView *host = (__bridge MarginInputView *)rawHost;
    UIEdgeInsets insets = host.surface.safeAreaInsets;
    CGPoint point = [host.surface convertPoint:CGPointMake(x + insets.left, y + insets.top) toView:host];
    [host presentMenuAt:point];
}

void margin_update_handles(void *rawHost) {
    [(__bridge MarginInputView *)rawHost updateHandles];
}

void margin_install_input(void *rawView, void *rawController, void *context) {
    UIView *surface = (__bridge UIView *)rawView;
    UIViewController *controller = (__bridge UIViewController *)rawController;
    // Register winit's window now, so MarginSceneDelegate can attach it as
    // soon as UIKit connects the scene.
    margin_ios_register_window(surface.window);
    // UIKit owns the hierarchy; winit keeps its original surface and controller.
    dispatch_async(dispatch_get_main_queue(), ^{
        if (controller.view != surface) {
            margin_drop_input(context);
            return;
        }
        MarginInputView *host = [[MarginInputView alloc] initWithFrame:surface.frame];
        host.context = context;
        host.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        host.surface = surface;
        controller.view = host;
        [host addSubview:surface];
        surface.translatesAutoresizingMaskIntoConstraints = NO;
        if (@available(iOS 17.0, *)) host.keyboardLayoutGuide.usesBottomSafeArea = NO;
        [NSLayoutConstraint activateConstraints:@[
            [surface.topAnchor constraintEqualToAnchor:host.topAnchor],
            [surface.leadingAnchor constraintEqualToAnchor:host.leadingAnchor],
            [surface.trailingAnchor constraintEqualToAnchor:host.trailingAnchor],
            [surface.bottomAnchor constraintEqualToAnchor:host.keyboardLayoutGuide.topAnchor]
        ]];
        host.menu = [[UIEditMenuInteraction alloc] initWithDelegate:host];
        [host addInteraction:host.menu];
        host.startHandle = [host addHandle:YES];
        host.endHandle = [host addHandle:NO];
        margin_input_ready(context, (__bridge void *)host);
        g_theme_host = host;
        // In case the surface had no window yet when it was installed.
        margin_ios_register_window(host.window);
        if (@available(iOS 17.0, *)) {
            [host registerForTraitChanges:@[UITraitUserInterfaceStyle.class]
                               withAction:@selector(systemStyleDidChange)];
        }
        refresh_theme(host);
        [NSNotificationCenter.defaultCenter addObserver:host selector:@selector(keyboardDidShow:)
            name:UIKeyboardDidShowNotification object:nil];
        [host addTextGesture:[[UILongPressGestureRecognizer alloc] initWithTarget:host action:@selector(textGesture:)]];
        UITapGestureRecognizer *previous = nil;
        for (NSUInteger taps = 1; taps <= 3; taps++) {
            UITapGestureRecognizer *tap = [[UITapGestureRecognizer alloc] initWithTarget:host action:@selector(textGesture:)];
            tap.numberOfTapsRequired = taps;
            [previous requireGestureRecognizerToFail:tap];
            [host addTextGesture:tap];
            previous = tap;
        }
    });
}

void margin_ios_refresh_theme(void) {
    if (NSThread.isMainThread && g_theme_host) refresh_theme(g_theme_host);
}

bool margin_ios_system_is_dark(void) {
    if (!NSThread.isMainThread) return false;
    return ios_system_is_dark(g_theme_host);
}

void margin_ios_set_theme(int mode, bool dark) {
    dispatch_block_t work = ^{
        g_theme_mode = mode;
        g_theme_dark = dark;
        apply_ios_theme(g_theme_host);
        if (mode == 0) {
            margin_ios_theme_changed(ios_system_is_dark(g_theme_host));
        }
    };
    if (NSThread.isMainThread) work();
    else dispatch_async(dispatch_get_main_queue(), work);
}
