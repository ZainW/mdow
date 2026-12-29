// WebKit, for what Mdow doesn't draw itself: HTML files shown as the page itself, with the page's
// scripts off, and printing or exporting a document as a paginated PDF with real text. Pages that have
// no dark mode are darkened in dark mode by a script in Mdow's own content world.
//
// WebKit is loaded by the first page that needs it, so its classes are only ever looked up by name.
#if !__has_feature(objc_arc)
#error "pkg/ui/mac requires -fobjc-arc"
#endif
#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>
#include <dlfcn.h>
#include <math.h>
#include <stdint.h>
#include "ui_abi.h"

static Class wk(NSString *name) {
    static void *framework;
    if (!framework) framework = dlopen("/System/Library/Frameworks/WebKit.framework/WebKit", RTLD_LAZY);
    return framework ? NSClassFromString(name) : Nil;
}

static NSString *number(uint64_t n) { return [NSString stringWithFormat:@"%llu", n]; }

@interface MdowWeb : NSObject <WKNavigationDelegate>
@property (nonatomic, assign) uint64_t window;
@property (nonatomic, assign) uint64_t pane;
@property (nonatomic, copy) NSString *path;
@property (nonatomic, strong) WKWebView *view;
@property (nonatomic, assign) bool dark;
@property (nonatomic, assign) double zoom;
@property (nonatomic, assign) bool loaded;
// A match to select once the page has loaded.
@property (nonatomic, copy) NSString *wanted;
@property (nonatomic, assign) uint64_t wantedAt;
// Printed once the page has loaded: the window the panel hangs on, its title and where to save.
@property (nonatomic, assign) bool prints;
@property (nonatomic, assign) uint64_t host;
@property (nonatomic, copy) NSString *title;
@property (nonatomic, copy) NSString *save;
@end

// By window and pane: pane numbers are only unique within a window.
static NSMutableDictionary<NSString *, MdowWeb *> *g_webs;
// Pages kept alive while they print.
static NSMutableArray<MdowWeb *> *g_printing;

static NSString *key_of(uint64_t window, uint64_t pane) { return [NSString stringWithFormat:@"%llu/%llu", window, pane]; }

static NSString *const DARK_SCRIPT = @"(() => {\n"
    "  if (window.__mdowSetDark) return;\n"
    "  const supportsDark = () => {\n"
    "    const meta = document.querySelector('meta[name=\"color-scheme\"]');\n"
    "    if (meta && /dark/i.test(meta.content)) return true;\n"
    "    if (/dark/.test(getComputedStyle(document.documentElement).colorScheme || '')) return true;\n"
    "    for (const sheet of document.styleSheets) {\n"
    "      try {\n"
    "        for (const rule of sheet.cssRules) {\n"
    "          if (rule.media && /prefers-color-scheme:\\s*dark/.test(rule.media.mediaText)) return true;\n"
    "        }\n"
    "      } catch (error) {}\n"
    "    }\n"
    "    return false;\n"
    "  };\n"
    "  const native = window.__mdowNative ?? (window.__mdowNative = supportsDark());\n"
    "  window.__mdowSetDark = (on) => {\n"
    "    let style = document.getElementById('__mdow-dark');\n"
    "    if (native || !on) { if (style) style.remove(); return false; }\n"
    "    if (style) return true;\n"
    "    style = document.createElement('style');\n"
    "    style.id = '__mdow-dark';\n"
    "    style.textContent = `\n"
    "      html { background: #1b1b1b !important; }\n"
    "      body { filter: invert(1) hue-rotate(180deg); background: #e4e4e4; min-height: 100vh; }\n"
    "      img, video, picture, canvas, iframe, object, embed, svg image,\n"
    "      [style*=\"background-image\"] { filter: invert(1) hue-rotate(180deg); }`;\n"
    "    document.documentElement.appendChild(style);\n"
    "    return true;\n"
    "  };\n"
    "})();\n";

static void apply_dark(WKWebView *web, bool on) {
    NSString *script = [DARK_SCRIPT stringByAppendingFormat:@"window.__mdowSetDark(%@) ?? false", on ? @"true" : @"false"];
    [web evaluateJavaScript:script inFrame:nil inContentWorld:[wk(@"WKContentWorld") defaultClientWorld]
          completionHandler:^(id result, NSError *error) {
        (void)error;
        // WebKit paints past the page's ends in the page's own colour, sampled before it was darkened;
        // a fixed colour stands in.
        bool darkened = [result respondsToSelector:@selector(boolValue)] && [result boolValue];
        double v = 0x1b / 255.0;
        web.underPageBackgroundColor = darkened ? [NSColor colorWithSRGBRed:v green:v blue:v alpha:1.0] : nil;
    }];
}

// Finds `query`, then `more` times again while it finds it, and tells whether the last time did.
static void find_in(MdowWeb *w, NSString *query, bool backwards, uint64_t more) {
    WKFindConfiguration *how = [[wk(@"WKFindConfiguration") alloc] init];
    how.backwards = backwards;
    how.caseSensitive = NO;
    how.wraps = YES;
    [w.view findString:query withConfiguration:how completionHandler:^(WKFindResult *result) {
        if (result.matchFound && more > 0) find_in(w, query, backwards, more - 1);
        else ui_mac_happened('n', @[number(w.window), number(w.pane), result.matchFound ? @"1" : @"0"]);
    }];
}

// Selects match `at`, counting from the top: with nothing selected, WebKit's find starts there.
static void select_match(MdowWeb *w, NSString *query, uint64_t at) {
    [w.view evaluateJavaScript:@"getSelection().removeAllRanges(); true" inFrame:nil
                inContentWorld:[wk(@"WKContentWorld") defaultClientWorld]
             completionHandler:^(id result, NSError *error) {
        (void)result;
        (void)error;
        find_in(w, query, false, at);
    }];
}

static void run_print(WKWebView *web, uint64_t host, NSString *save, NSString *title) {
    NSWindow *over = (__bridge NSWindow *)ui_shell_window(host);
    if (!over) return;
    NSPrintInfo *info = [NSPrintInfo.sharedPrintInfo copy];
    info.horizontalPagination = NSPrintingPaginationModeFit;
    info.verticalPagination = NSPrintingPaginationModeAutomatic;
    info.horizontallyCentered = NO;
    info.verticallyCentered = NO;
    info.topMargin = info.bottomMargin = info.leftMargin = info.rightMargin = 54.0;
    if (save.length > 0) {
        info.jobDisposition = NSPrintSaveJob;
        info.dictionary[NSPrintJobSavingURL] = [NSURL fileURLWithPath:save];
    }
    NSPrintOperation *op = [web printOperationWithPrintInfo:info];
    op.view.frame = NSMakeRect(0.0, 0.0, info.paperSize.width - 108.0, 100.0);
    op.jobTitle = title;
    op.showsPrintPanel = save.length == 0;
    op.showsProgressPanel = YES;
    [op runOperationModalForWindow:over delegate:nil didRunSelector:NULL contextInfo:NULL];
}

@implementation MdowWeb
- (void)webView:(WKWebView *)web didFinishNavigation:(WKNavigation *)navigation {
    (void)navigation;
    if (self.prints) {
        self.prints = false;
        run_print(web, self.host, self.save, self.title);
        return;
    }
    apply_dark(web, self.dark);
    self.loaded = true;
    if (self.wanted) {
        select_match(self, self.wanted, self.wantedAt);
        self.wanted = nil;
    }
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action
                                                 decisionHandler:(void (^)(WKNavigationActionPolicy))decide {
    NSURL *url = action.request.URL;
    if (!url || action.navigationType != WKNavigationTypeLinkActivated) {
        decide(WKNavigationActionPolicyAllow);
        return;
    }
    // Links within the page scroll in place; everything else goes through the app.
    NSString *text = url.absoluteString ?: @"";
    NSString *page = [web.URL.absoluteString componentsSeparatedByString:@"#"].firstObject ?: @"";
    if ([text containsString:@"#"] && page.length > 0 && [text hasPrefix:page]) {
        decide(WKNavigationActionPolicyAllow);
        return;
    }
    decide(WKNavigationActionPolicyCancel);
    bool tab = (action.modifierFlags & NSEventModifierFlagCommand) != 0;
    ui_mac_happened('u', @[number(self.window), number(self.pane), text, tab ? @"1" : @"0"]);
}
@end

static WKWebView *make_view(MdowWeb *w, NSRect frame) {
    WKWebViewConfiguration *config = [[wk(@"WKWebViewConfiguration") alloc] init];
    if (!config) return nil;
    // Pages are shown, never run. Mdow's own scripts run in a separate world.
    config.defaultWebpagePreferences.allowsContentJavaScript = NO;
    config.websiteDataStore = [wk(@"WKWebsiteDataStore") nonPersistentDataStore];
    WKWebView *view = [[wk(@"WKWebView") alloc] initWithFrame:frame configuration:config];
    // Files dropped on a page go to the window under it, which opens them.
    [view unregisterDraggedTypes];
    view.navigationDelegate = w;
    view.allowsMagnification = YES;
    return view;
}

// Shows the page at `path` over the rectangle its pane has, or hides it where it has none to show.
// `corners` are the ones to round: 1 for the top left, 2 the top right, 4 the bottom left, 8 the bottom right.
void blood_mac_web_show(uint64_t host, uint64_t window, uint64_t pane, const uint8_t *path, uint64_t path_len,
                        uint64_t dark, float zoom, uint64_t visible, float x, float y, float width, float height,
                        float radius, uint64_t corners) {
    @autoreleasepool {
        NSView *under = (__bridge NSView *)ui_shell_view(host);
        NSString *at = ui_mac_str(path, path_len);
        if (!under.superview || at.length == 0) return;
        if (!g_webs) g_webs = [NSMutableDictionary dictionary];
        NSString *key = key_of(window, pane);
        MdowWeb *w = g_webs[key];
        if (w && ![w.path isEqualToString:at]) {
            [w.view removeFromSuperview];
            w = nil;
        }
        double scale = ui_shell_scale_of((__bridge void *)under);
        NSRect frame = [under.superview convertRect:NSMakeRect(x * scale, y * scale, width * scale, height * scale) fromView:under];
        if (!w) {
            w = [[MdowWeb alloc] init];
            w.window = window;
            w.pane = pane;
            w.path = at;
            w.zoom = 1.0;
            w.dark = dark != 0u;
            w.view = make_view(w, frame);
            if (!w.view) return;
            g_webs[key] = w;
            [under.superview addSubview:w.view positioned:NSWindowAbove relativeTo:under];
            NSURL *file = [NSURL fileURLWithPath:at];
            [w.view loadFileURL:file allowingReadAccessToURL:file.URLByDeletingLastPathComponent];
        }
        if (w.dark != (dark != 0u)) {
            w.dark = dark != 0u;
            apply_dark(w.view, w.dark);
        }
        if (fabs(w.zoom - (double)zoom) > 0.001) {
            w.zoom = zoom;
            w.view.pageZoom = zoom;
        }
        if (visible != 0u && !NSEqualRects(w.view.frame, frame)) w.view.frame = frame;
        w.view.wantsLayer = YES;
        CALayer *layer = w.view.layer;
        // A flipped view's layer counts from the top, as Mdow does.
        bool down = w.view.flipped;
        CACornerMask top = (corners & 1u ? kCALayerMinXMinYCorner : 0u) | (corners & 2u ? kCALayerMaxXMinYCorner : 0u);
        CACornerMask bottom = (corners & 4u ? kCALayerMinXMaxYCorner : 0u) | (corners & 8u ? kCALayerMaxXMaxYCorner : 0u);
        if (!down) {
            top = (corners & 1u ? kCALayerMinXMaxYCorner : 0u) | (corners & 2u ? kCALayerMaxXMaxYCorner : 0u);
            bottom = (corners & 4u ? kCALayerMinXMinYCorner : 0u) | (corners & 8u ? kCALayerMaxXMinYCorner : 0u);
        }
        if (layer.maskedCorners != (top | bottom) || fabs(layer.cornerRadius - (double)radius * scale) > 0.01 || !layer.masksToBounds) {
            layer.cornerRadius = (double)radius * scale;
            layer.maskedCorners = top | bottom;
            layer.masksToBounds = YES;
        }
        if (w.view.hidden != (visible == 0u)) {
            // Hidden with the keyboard still on it, a page would keep the app's own keys.
            if (visible == 0u && [w.view.window.firstResponder isKindOfClass:NSView.class]
                && [(NSView *)w.view.window.firstResponder isDescendantOf:w.view]) [w.view.window makeFirstResponder:under];
            w.view.hidden = visible == 0u;
        }
    }
}

// Drops the pages of a window's panes but these.
void blood_mac_web_keep(uint64_t window, const uint64_t *panes, uint64_t count) {
    @autoreleasepool {
        for (NSString *key in g_webs.allKeys) {
            MdowWeb *w = g_webs[key];
            bool keep = w.window != window;
            for (uint64_t i = 0; i < count && !keep; i++) keep = panes[i] == w.pane;
            if (keep) continue;
            [w.view removeFromSuperview];
            [g_webs removeObjectForKey:key];
        }
    }
}

void blood_mac_web_reload(uint64_t window, uint64_t pane) { [g_webs[key_of(window, pane)].view reload]; }

// Finds `query` in the page, selecting the next match or the one before; 'n' tells whether there is one.
void blood_mac_web_find(uint64_t window, uint64_t pane, const uint8_t *query, uint64_t len, uint64_t backwards) {
    @autoreleasepool {
        MdowWeb *w = g_webs[key_of(window, pane)];
        if (w && len > 0u) find_in(w, ui_mac_str(query, len), backwards != 0u, 0u);
    }
}

// Selects match `at` of `query`, now or once the page has loaded. 0 while the pane doesn't show `path`.
uint64_t blood_mac_web_reveal(uint64_t window, uint64_t pane, const uint8_t *path, uint64_t path_len,
                              const uint8_t *query, uint64_t query_len, uint64_t at) {
    @autoreleasepool {
        MdowWeb *w = g_webs[key_of(window, pane)];
        if (!w || ![w.path isEqualToString:ui_mac_str(path, path_len)]) return 0uLL;
        if (w.loaded) {
            select_match(w, ui_mac_str(query, query_len), at);
        } else {
            w.wanted = ui_mac_str(query, query_len);
            w.wantedAt = at;
        }
        return 1uLL;
    }
}

// Prints the pane's own page where `html` is empty; else lays out the page at `html`, a temporary file,
// out of sight and prints that once it has loaded. With `save`, a PDF is written there instead.
void blood_mac_print(uint64_t host, uint64_t window, uint64_t pane, const uint8_t *html, uint64_t html_len,
                     const uint8_t *save, uint64_t save_len, const uint8_t *title, uint64_t title_len) {
    @autoreleasepool {
        if (html_len == 0u) {
            WKWebView *view = g_webs[key_of(window, pane)].view;
            if (view) run_print(view, host, ui_mac_str(save, save_len), ui_mac_str(title, title_len));
            return;
        }
        MdowWeb *w = [[MdowWeb alloc] init];
        w.prints = true;
        w.host = host;
        w.save = ui_mac_str(save, save_len);
        w.title = ui_mac_str(title, title_len);
        w.view = make_view(w, NSMakeRect(0.0, 0.0, 612.0, 792.0));
        if (!w.view) return;
        if (!g_printing) g_printing = [NSMutableArray array];
        if (g_printing.count > 4) [g_printing removeObjectAtIndex:0];
        [g_printing addObject:w];
        // Pictures may be anywhere on disk: the page is Mdow's own and runs no scripts.
        [w.view loadFileURL:[NSURL fileURLWithPath:ui_mac_str(html, html_len)] allowingReadAccessToURL:[NSURL fileURLWithPath:@"/"]];
    }
}

void blood_mac_page_setup(void) {
    @autoreleasepool { [NSApp runPageLayout:nil]; }
}
