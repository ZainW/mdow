// What Mdow asks of the Mac around its windows: the menu bar, light or dark, reduced motion, open and
// save panels, files from Finder, the Dock and its recent documents, watched folders, the system's
// voice, sharing and Look Up. app/mac.blood binds it, and web_mac.m has the pages WebKit draws.
//
// Everything here runs on the main thread but the watcher's callbacks, which come on a queue of
// their own: they reach the app through `ui_mac_happened`, like the rest, and never touch AppKit.
#if !__has_feature(objc_arc)
#error "pkg/ui/mac requires -fobjc-arc"
#endif
#import <Cocoa/Cocoa.h>
#import <AVFAudio/AVFAudio.h>
#import <CoreServices/CoreServices.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <limits.h>
#include <math.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include "ui_abi.h"

static pthread_mutex_t g_mu = PTHREAD_MUTEX_INITIALIZER;
// Oldest first, each a letter and its words with a NUL between them (app/mac.blood).
static NSMutableArray<NSData *> *g_happened;
static bool g_started = false;

NSString *ui_mac_str(const uint8_t *bytes, uint64_t len) {
    if (!bytes || len == 0u) return @"";
    return [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSUTF8StringEncoding] ?: @"";
}

void ui_mac_happened(char kind, NSArray<NSString *> *words) {
    NSMutableData *said = [NSMutableData dataWithBytes:&kind length:1];
    for (NSUInteger i = 0; i < words.count; i++) {
        if (i > 0) [said appendBytes:"" length:1];
        // A word with a NUL of its own would be read as two.
        NSString *word = [words[i] stringByReplacingOccurrencesOfString:@"\0" withString:@""];
        [said appendData:[word dataUsingEncoding:NSUTF8StringEncoding] ?: [NSData data]];
    }
    pthread_mutex_lock(&g_mu);
    if (!g_happened) g_happened = [NSMutableArray array];
    [g_happened addObject:said];
    pthread_mutex_unlock(&g_mu);
    ui_shell_wake();
}

uint64_t blood_mac_next(uint8_t *out, uint64_t cap) {
    pthread_mutex_lock(&g_mu);
    NSData *said = g_happened.firstObject;
    uint64_t len = said.length;
    if (len > 0u && len <= cap && out) {
        memcpy(out, said.bytes, len);
        [g_happened removeObjectAtIndex:0];
    }
    pthread_mutex_unlock(&g_mu);
    return len;
}

static NSString *number(uint64_t n) { return [NSString stringWithFormat:@"%llu", n]; }

// MARK: Light, dark, motion

// The system's own setting, whatever this app's appearance is set to.
static bool system_dark(void) {
    NSString *style = [NSUserDefaults.standardUserDefaults stringForKey:@"AppleInterfaceStyle"];
    return [style isKindOfClass:NSString.class] && [style caseInsensitiveCompare:@"Dark"] == NSOrderedSame;
}

// Always shown, unless the system says overlay or the pointing device is a trackpad under Automatic.
static bool system_scroll_bars_always(void) {
    NSString *pref = [NSUserDefaults.standardUserDefaults stringForKey:@"AppleShowScrollBars"];
    if ([pref isKindOfClass:NSString.class]) {
        if ([pref caseInsensitiveCompare:@"Always"] == NSOrderedSame) return true;
        if ([pref caseInsensitiveCompare:@"WhenScrolling"] == NSOrderedSame) return false;
    }
    return NSScroller.preferredScrollerStyle != NSScrollerStyleOverlay;
}

static bool system_scroller_jumps(void) {
    return [NSUserDefaults.standardUserDefaults boolForKey:@"AppleScrollerPagingBehavior"];
}

@interface MdowDesk : NSObject <AVSpeechSynthesizerDelegate>
- (void)themeChanged:(NSNotification *)n;
- (void)displayChanged:(NSNotification *)n;
- (void)scrollBarsChanged:(NSNotification *)n;
- (void)picked:(NSMenuItem *)item;
- (void)chose:(NSMenuItem *)item;
- (void)quitAsked:(NSAppleEventDescriptor *)event reply:(NSAppleEventDescriptor *)reply;
@end

static MdowDesk *g_desk;
// The id of the item picked in the pop-up menu that's open.
static NSString *g_chosen;

@implementation MdowDesk
- (void)themeChanged:(NSNotification *)n {
    (void)n;
    ui_mac_happened('d', @[system_dark() ? @"1" : @"0"]);
}
- (void)displayChanged:(NSNotification *)n {
    (void)n;
    ui_mac_happened('r', @[NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion ? @"1" : @"0"]);
}
- (void)scrollBarsChanged:(NSNotification *)n {
    (void)n;
    ui_mac_happened('b', @[system_scroll_bars_always() ? @"1" : @"0", system_scroller_jumps() ? @"1" : @"0"]);
}
- (void)picked:(NSMenuItem *)item {
    if ([item.representedObject isKindOfClass:NSString.class]) ui_mac_happened('m', @[item.representedObject]);
}
- (void)chose:(NSMenuItem *)item { g_chosen = item.representedObject; }
// The Dock's Quit, a log out, a restart. Answering normally says the app is on its way, where
// refusing to terminate, as -applicationShouldTerminate: would have to, calls the log out off.
- (void)quitAsked:(NSAppleEventDescriptor *)event reply:(NSAppleEventDescriptor *)reply {
    (void)event;
    (void)reply;
    ui_mac_happened('q', @[]);
}
- (void)speechSynthesizer:(AVSpeechSynthesizer *)voice didFinishSpeechUtterance:(AVSpeechUtterance *)words {
    (void)words;
    ui_mac_happened('e', @[voice.speaking ? @"1" : @"0"]);
}
- (void)speechSynthesizer:(AVSpeechSynthesizer *)voice didCancelSpeechUtterance:(AVSpeechUtterance *)words {
    (void)words;
    ui_mac_happened('e', @[voice.speaking ? @"1" : @"0"]);
}
@end

// MARK: The menu bar

static NSMenu *g_app_menu;
static NSMenu *g_edit;
static NSMenu *g_window;

static NSString *app_name(void) {
    for (NSString *key in @[@"CFBundleDisplayName", @"CFBundleName"]) {
        id name = [NSBundle.mainBundle objectForInfoDictionaryKey:key];
        if ([name isKindOfClass:NSString.class] && [name length] > 0) return name;
    }
    return @"Mdow";
}

// The character AppKit matches and draws for a key as app/menu.blood names it.
static NSString *equivalent(NSString *key) {
    if ([key isEqualToString:@"comma"]) return @",";
    if ([key isEqualToString:@"plus"]) return @"+";
    if ([key isEqualToString:@"tab"]) return @"\t";
    if ([key isEqualToString:@"up"]) return @"\uF700";
    if ([key isEqualToString:@"down"]) return @"\uF701";
    return key.length == 1 ? key : @"";
}

static void set_keys(NSMenuItem *item, NSString *keys) {
    if (keys.length == 0) return;
    NSArray<NSString *> *parts = [keys componentsSeparatedByString:@"+"];
    NSEventModifierFlags mask = 0;
    for (NSUInteger i = 0; i + 1 < parts.count; i++) {
        if ([parts[i] isEqualToString:@"mod"]) mask |= NSEventModifierFlagCommand;
        else if ([parts[i] isEqualToString:@"shift"]) mask |= NSEventModifierFlagShift;
        else if ([parts[i] isEqualToString:@"alt"]) mask |= NSEventModifierFlagOption;
        else if ([parts[i] isEqualToString:@"ctrl"]) mask |= NSEventModifierFlagControl;
    }
    item.keyEquivalent = equivalent(parts.lastObject);
    item.keyEquivalentModifierMask = mask;
}

static NSMenuItem *add(NSMenu *menu, NSString *title, SEL action, NSString *keys) {
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:title action:action keyEquivalent:@""];
    set_keys(item, keys);
    [menu addItem:item];
    return item;
}

static void hang(NSMenu *bar, NSMenu *menu) {
    for (NSMenuItem *old in menu.supermenu.itemArray) {
        if (old.submenu == menu) { old.submenu = nil; break; }
    }
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:menu.title action:nil keyEquivalent:@""];
    item.submenu = menu;
    [bar addItem:item];
}

// The menu called `title` in `in`, made at its end the first time.
static NSMenu *under(NSMenu *in, NSString *title) {
    for (NSMenuItem *item in in.itemArray) {
        if (item.submenu && [item.submenu.title isEqualToString:title]) return item.submenu;
    }
    NSMenu *menu = [[NSMenu alloc] initWithTitle:title];
    menu.autoenablesItems = NO;
    hang(in, menu);
    return menu;
}

// The whole bar, from the app's own items in the order they stand: records with a newline after
// each, and in a record the menu ("File", "File/Open Recent", empty for the app's own), the id (empty
// for a separator), the title, the keys, and "1" for ticked and for greyed out, a NUL between them.
void blood_mac_menu(const uint8_t *items, uint64_t len) {
    if (!g_started) return;
    @autoreleasepool {
        NSString *name = app_name();
        NSMenu *bar = [[NSMenu alloc] init];
        g_app_menu = [[NSMenu alloc] initWithTitle:name];
        hang(bar, g_app_menu);
        add(g_app_menu, [@"About " stringByAppendingString:name], @selector(orderFrontStandardAboutPanel:), @"");
        [g_app_menu addItem:NSMenuItem.separatorItem];

        (void)under(bar, @"File");
        // Kept from one bar to the next: AppKit adds AutoFill, Dictation and Emoji & Symbols to the
        // Edit menu there is when the app finishes launching, and to no later one.
        bool fresh_edit = !g_edit;
        if (fresh_edit) {
            g_edit = [[NSMenu alloc] initWithTitle:@"Edit"];
            add(g_edit, @"Undo", @selector(undo:), @"mod+z");
            add(g_edit, @"Redo", @selector(redo:), @"shift+mod+z");
            [g_edit addItem:NSMenuItem.separatorItem];
            add(g_edit, @"Cut", @selector(cut:), @"mod+x");
            add(g_edit, @"Copy", @selector(copy:), @"mod+c");
            add(g_edit, @"Paste", @selector(paste:), @"mod+v");
            add(g_edit, @"Select All", @selector(selectAll:), @"mod+a");
        }
        hang(bar, g_edit);
        (void)under(bar, @"View");
        (void)under(bar, @"Go");
        g_window = under(bar, @"Window");
        g_window.autoenablesItems = YES;
        add(g_window, @"Minimize", @selector(performMiniaturize:), @"mod+m");
        add(g_window, @"Zoom", @selector(performZoom:), @"");
        [g_window addItem:NSMenuItem.separatorItem];
        add(g_window, @"Bring All to Front", @selector(arrangeInFront:), @"");

        for (NSString *record in [ui_mac_str(items, len) componentsSeparatedByString:@"\n"]) {
            NSArray<NSString *> *f = [record componentsSeparatedByString:@"\0"];
            if (f.count != 6 || (!fresh_edit && [f[0] hasPrefix:@"Edit"])) continue;
            NSMenu *menu = g_app_menu;
            if (f[0].length > 0) {
                menu = bar;
                for (NSString *step in [f[0] componentsSeparatedByString:@"/"]) menu = under(menu, step);
            }
            if (f[1].length == 0) {
                [menu addItem:NSMenuItem.separatorItem];
                continue;
            }
            NSMenuItem *item = add(menu, f[2], @selector(picked:), f[3]);
            item.target = g_desk;
            item.representedObject = f[1];
            item.state = [f[4] isEqualToString:@"1"] ? NSControlStateValueOn : NSControlStateValueOff;
            item.enabled = ![f[5] isEqualToString:@"1"];
        }

        [g_app_menu addItem:NSMenuItem.separatorItem];
        NSMenu *services = [[NSMenu alloc] initWithTitle:@"Services"];
        add(g_app_menu, @"Services", nil, @"").submenu = services;
        [g_app_menu addItem:NSMenuItem.separatorItem];
        add(g_app_menu, [@"Hide " stringByAppendingString:name], @selector(hide:), @"mod+h");
        add(g_app_menu, @"Hide Others", @selector(hideOtherApplications:), @"alt+mod+h");
        add(g_app_menu, @"Show All", @selector(unhideAllApplications:), @"");
        [g_app_menu addItem:NSMenuItem.separatorItem];
        add(g_app_menu, [@"Quit " stringByAppendingString:name], @selector(cmdQuit:), @"mod+q");

        ui_shell_own_menus(bar, g_edit);
        NSApp.servicesMenu = services;
        NSApp.windowsMenu = g_window;
        NSApp.helpMenu = under(bar, @"Help");
    }
}

// MARK: Pop-up menus and tooltips

static NSRect in_view(NSView *view, float x, float y, float w, float h) {
    double scale = view.bounds.size.width > 0.0 ? ui_shell_scale_of((__bridge void *)view) : 1.0;
    return NSMakeRect(x * scale, y * scale, w * scale, h * scale);
}

// The menu to open once the app has drawn: over which of its items, at a point of the view's or from
// a rect of it, and whose. A field's own menu is for no window's handler: its items are the Edit menu's.
static struct {
    NSMenu *menu;
    NSMenuItem *over;
    NSRect from;
    uint64_t host, window;
    bool field;
} g_popup;

// Where a menu that hung from a control was closed, and when: the press that closes it comes to the view
// as well, and would open it again.
static struct { __weak NSView *view; NSRect at; NSTimeInterval when; } g_closed;

// The field under the pointer, and where: none, one without the keyboard, with it, or with words selected
// that may be copied.
static struct { uint64_t host, how; NSRect at; } g_field;

// A menu opens a frame or two after it's asked for: under it the window only goes on with what's moving,
// so the app draws first what the press did.
static const double MENU_WAITS = 0.03;

bool ui_mac_menu_coming(void) { return g_popup.menu != nil; }

static void set_symbol(NSMenuItem *item, NSString *name) {
    if (name.length == 0) return;
    item.image = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
    // macOS 27 hides the pictures of a menu's items unless they ask to be seen.
    if ([item respondsToSelector:NSSelectorFromString(@"setPreferredImageVisibility:")]) [item setValue:@1 forKey:@"preferredImageVisibility"];
}

// Opens a menu from its items in order: records with a newline after each, and in a record the title of
// the menu it's in (empty for the first), the id (empty for a separator), the title, the symbol, and "1"
// for ticked and for greyed out, a NUL between them. It hangs from the rect, or lies over it by its
// ticked item where `over` says so. What was picked comes back as 'c'.
void blood_mac_popup(uint64_t host, uint64_t window, const uint8_t *items, uint64_t len, float x, float y, float w, float h, uint64_t over) {
    if (!g_started) return;
    @autoreleasepool {
        NSView *view = (__bridge NSView *)ui_shell_view(host);
        if (!view) { ui_mac_happened('c', @[number(window)]); return; }
        NSMenu *menu = [[NSMenu alloc] init];
        menu.autoenablesItems = NO;
        g_popup.over = nil;
        for (NSString *record in [ui_mac_str(items, len) componentsSeparatedByString:@"\n"]) {
            NSArray<NSString *> *f = [record componentsSeparatedByString:@"\0"];
            if (f.count != 6) continue;
            NSMenu *in = f[0].length > 0 ? under(menu, f[0]) : menu;
            if (f[1].length == 0) { [in addItem:NSMenuItem.separatorItem]; continue; }
            NSMenuItem *item = add(in, f[2], @selector(chose:), @"");
            item.target = g_desk;
            item.representedObject = f[1];
            item.state = [f[4] isEqualToString:@"1"] ? NSControlStateValueOn : NSControlStateValueOff;
            item.enabled = ![f[5] isEqualToString:@"1"];
            set_symbol(item, f[3]);
            if (over != 0u && item.state == NSControlStateValueOn) g_popup.over = item;
        }
        g_popup.menu = menu;
        g_popup.from = in_view(view, x, y, w, h);
        g_popup.host = host;
        g_popup.window = window;
        g_popup.field = false;
        menu.minimumWidth = g_popup.from.size.width;
        ui_shell_menu_opens(host);
        ui_shell_menu_soon(MENU_WAITS);
    }
}

void blood_mac_over_field(uint64_t host, uint64_t how, float x, float y, float w, float h) {
    NSView *view = (__bridge NSView *)ui_shell_view(host);
    g_field.host = host;
    g_field.how = view ? how : 0u;
    g_field.at = view ? in_view(view, x, y, w, h) : NSZeroRect;
}

void ui_mac_right_click(void *view_, uint64_t host, NSEvent *e) {
    if (!g_started || g_field.host != host || g_field.how == 0u) return;
    NSView *view = (__bridge NSView *)view_;
    // The pointer may have left it since the app last drew.
    if (!NSPointInRect([view convertPoint:e.locationInWindow fromView:nil], g_field.at)) return;
    // One with the keyboard puts its caret there itself (`right_press` in `kit`).
    if (g_field.how == 1u) ui_shell_click(host, e);
    g_popup.menu = [[NSMenu alloc] init];
    g_popup.menu.autoenablesItems = NO;
    g_popup.over = nil;
    g_popup.from = (NSRect){ [view convertPoint:e.locationInWindow fromView:nil], NSZeroSize };
    g_popup.host = host;
    g_popup.field = true;
    // The pointer stays on the field, which says by then whether words are selected in it.
    ui_shell_menu_soon(MENU_WAITS);
}

void ui_mac_open_menu(void) {
    NSMenu *menu = g_popup.menu;
    if (!menu) return;
    g_popup.menu = nil;
    uint64_t host = g_popup.host, window = g_popup.window;
    bool field = g_popup.field;
    NSRect from = g_popup.from;
    NSMenuItem *over = g_popup.over;
    g_popup.over = nil;
    g_chosen = nil;
    NSView *view = (__bridge NSView *)ui_shell_view(host);
    if (view.window.visible) {
        if (field) {
            bool some = g_field.how == 3u;
            // By way of an action of our own: AppKit gives an item with one of these a picture.
            for (NSString *what in @[@"Cut", @"Copy", @"Paste"]) {
                NSMenuItem *item = add(menu, what, @selector(chose:), @"");
                item.target = g_desk;
                item.representedObject = [what.lowercaseString stringByAppendingString:@":"];
                item.enabled = some || [what isEqualToString:@"Paste"];
            }
        }
        g_closed.view = nil;
        NSPoint at = NSMakePoint(from.origin.x, over ? NSMinY(from) : NSMaxY(from));
        BOOL chose = [menu popUpMenuPositioningItem:over atLocation:at inView:view];
        if (!chose && !NSIsEmptyRect(from)) {
            g_closed.view = view;
            g_closed.at = from;
            g_closed.when = NSProcessInfo.processInfo.systemUptime;
        }
        ui_shell_menu_closed(host);
        if (field && g_chosen) [NSApp sendAction:NSSelectorFromString(g_chosen) to:view from:nil];
    }
    if (!field) ui_mac_happened('c', g_chosen ? @[number(window), g_chosen] : @[number(window)]);
    g_chosen = nil;
}

bool ui_mac_menu_closed_by(NSEvent *e, void *view) {
    NSView *was = g_closed.view;
    g_closed.view = nil;
    return was && was == (__bridge NSView *)view && e.timestamp <= g_closed.when
        && NSPointInRect([was convertPoint:e.locationInWindow fromView:nil], g_closed.at);
}

// The tooltip of the control under the pointer, or none.
void blood_mac_tip(uint64_t host, const uint8_t *text, uint64_t len) {
    if (!g_started) return;
    @autoreleasepool { ui_shell_tip(host, ui_mac_str(text, len)); }
}

// ⌘1 to ⌘9 go to the window first, which may have something of its own to pick by number.
bool ui_mac_desk_leaves_key(NSEvent *e) {
    if (!g_started) return false;
    NSEventModifierFlags held = e.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagShift
        | NSEventModifierFlagOption | NSEventModifierFlagControl);
    NSString *key = e.charactersIgnoringModifiers;
    if (held != NSEventModifierFlagCommand || key.length != 1) return false;
    unichar c = [key characterAtIndex:0];
    return c >= '1' && c <= '9' && NSApp.keyWindow != nil;
}

// MARK: Panels

static NSWindow *free_for_sheet(uint64_t host) {
    NSWindow *win = (__bridge NSWindow *)ui_shell_window(host);
    return win && win.visible && !win.attachedSheet ? win : nil;
}

static void shown(NSSavePanel *panel, uint64_t host, void (^done)(NSModalResponse)) {
    NSWindow *over = free_for_sheet(host);
    if (over) [panel beginSheetModalForWindow:over completionHandler:done];
    else [panel beginWithCompletionHandler:done];
}

static NSArray<UTType *> *types(NSString *extensions) {
    NSMutableArray<UTType *> *out = [NSMutableArray array];
    for (NSString *ext in [extensions componentsSeparatedByString:@"\0"]) {
        UTType *type = ext.length > 0 ? [UTType typeWithFilenameExtension:ext] : nil;
        if (type) [out addObject:type];
    }
    return out;
}

// Asks for a document, or for a folder where there are no `extensions`. Answers 'f' or 'o' with the window's number and
// the path; nothing when it's cancelled.
void blood_mac_pick(uint64_t host, uint64_t window, const uint8_t *title, uint64_t title_len,
                    const uint8_t *extensions, uint64_t extensions_len) {
    if (!g_started) return;
    @autoreleasepool {
        bool folder = extensions_len == 0u;
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.canChooseFiles = !folder;
        panel.canChooseDirectories = folder;
        panel.allowsMultipleSelection = NO;
        // An open panel's title bar isn't drawn, so the words go over the list too.
        panel.title = ui_mac_str(title, title_len);
        panel.message = panel.title;
        if (!folder) panel.allowedContentTypes = types(ui_mac_str(extensions, extensions_len));
        shown(panel, host, ^(NSModalResponse response) {
            NSString *path = panel.URL.path;
            if (response == NSModalResponseOK && path.length > 0) ui_mac_happened(folder ? 'f' : 'o', @[number(window), path]);
        });
    }
}

// Asks where to save a file of the kind `name` ends in. Answers 's' with the window's number and the path.
void blood_mac_save(uint64_t host, uint64_t window, const uint8_t *title, uint64_t title_len,
                    const uint8_t *folder, uint64_t folder_len, const uint8_t *name, uint64_t name_len) {
    if (!g_started) return;
    @autoreleasepool {
        NSSavePanel *panel = [NSSavePanel savePanel];
        panel.title = ui_mac_str(title, title_len);
        panel.message = panel.title;
        panel.nameFieldStringValue = ui_mac_str(name, name_len);
        panel.allowedContentTypes = types(panel.nameFieldStringValue.pathExtension);
        NSString *at = ui_mac_str(folder, folder_len);
        if (at.length > 0) panel.directoryURL = [NSURL fileURLWithPath:at isDirectory:YES];
        shown(panel, host, ^(NSModalResponse response) {
            NSString *path = panel.URL.path;
            if (response == NSModalResponseOK && path.length > 0) ui_mac_happened('s', @[number(window), path]);
        });
    }
}

// MARK: Windows

// Whether macOS brings windows back: System Settings, Desktop & Dock, "Close windows when quitting
// an application", off.
uint64_t blood_mac_keeps_windows(void) {
    return [NSUserDefaults.standardUserDefaults boolForKey:@"NSQuitAlwaysKeepsWindows"] ? 1uLL : 0uLL;
}

// The size the window called `name` was left at, its width in the high half; 0 for none.
uint64_t blood_mac_saved_size(const uint8_t *name, uint64_t len) {
    @autoreleasepool {
        NSString *key = [@"NSWindow Frame " stringByAppendingString:ui_mac_str(name, len)];
        NSArray<NSString *> *f = [[NSUserDefaults.standardUserDefaults stringForKey:key] componentsSeparatedByString:@" "];
        if (f.count < 4) return 0uLL;
        NSInteger w = f[2].integerValue, h = f[3].integerValue;
        if (w < 1 || h < 1 || w > 32767 || h > 32767) return 0uLL;
        return ((uint64_t)w << 32) | (uint64_t)h;
    }
}

// Puts the window where the one called `name` was left, and has AppKit note where this one goes.
void blood_mac_remember(uint64_t host, const uint8_t *name, uint64_t len) {
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)ui_shell_window(host);
        [win setFrameUsingName:ui_mac_str(name, len)];
        [win setFrameAutosaveName:ui_mac_str(name, len)];
    }
}

// Adds a file to the Dock's menu and the system's recent items.
void blood_mac_note_recent(const uint8_t *path, uint64_t len) {
    if (!g_started) return;
    @autoreleasepool {
        NSString *at = ui_mac_str(path, len);
        if (at.length > 0) [NSDocumentController.sharedDocumentController noteNewRecentDocumentURL:[NSURL fileURLWithPath:at]];
    }
}

// MARK: Share, Look Up, speech

// The Share menu for a file, or for a link where `what` has a scheme, under a rectangle of the window's.
void blood_mac_share(uint64_t host, const uint8_t *what, uint64_t len, float x, float y, float w, float h) {
    if (!g_started) return;
    @autoreleasepool {
        NSView *view = (__bridge NSView *)ui_shell_view(host);
        NSString *text = ui_mac_str(what, len);
        NSURL *url = [text hasPrefix:@"/"] ? [NSURL fileURLWithPath:text] : [NSURL URLWithString:text];
        if (!view || !url) return;
        NSSharingServicePicker *picker = [[NSSharingServicePicker alloc] initWithItems:@[url]];
        [picker showRelativeToRect:in_view(view, x, y, w, h) ofView:view preferredEdge:NSRectEdgeMaxY];
    }
}

// The system's dictionary on some words, at a point of the window's.
void blood_mac_look_up(uint64_t host, const uint8_t *text, uint64_t len, float x, float y) {
    if (!g_started) return;
    @autoreleasepool {
        NSView *view = (__bridge NSView *)ui_shell_view(host);
        NSString *words = ui_mac_str(text, len);
        if (!view || words.length == 0) return;
        [view showDefinitionForAttributedString:[[NSAttributedString alloc] initWithString:words]
                                        atPoint:in_view(view, x, y, 0.0f, 0.0f).origin];
    }
}

static AVSpeechSynthesizer *g_voice;

void blood_mac_speak(const uint8_t *text, uint64_t len) {
    if (!g_started) return;
    @autoreleasepool {
        // Loaded by the first words spoken: most readers never ask for them.
        if (!dlopen("/System/Library/Frameworks/AVFAudio.framework/AVFAudio", RTLD_LAZY)) return;
        if (!g_voice) {
            g_voice = [[NSClassFromString(@"AVSpeechSynthesizer") alloc] init];
            g_voice.delegate = g_desk;
        }
        [g_voice stopSpeakingAtBoundary:AVSpeechBoundaryImmediate];
        id words = [NSClassFromString(@"AVSpeechUtterance") speechUtteranceWithString:ui_mac_str(text, len)];
        if (words) [g_voice speakUtterance:words];
    }
}

void blood_mac_hush(void) { [g_voice stopSpeakingAtBoundary:AVSpeechBoundaryImmediate]; }

// MARK: Watched folders

// One window's folders. FSEvents tells of whole trees and by resolved names, so what happened further
// down is left out, and each path is told by the name its folder was asked for by.
@interface MdowWatch : NSObject {
@public
    uint64_t window;
    FSEventStreamRef stream;
    NSDictionary<NSString *, NSArray<NSString *> *> *names;
}
@end
@implementation MdowWatch
@end

static NSMutableDictionary<NSNumber *, MdowWatch *> *g_watches;
static dispatch_queue_t g_watch_queue;

static void folders_changed(ConstFSEventStreamRef stream, void *info, size_t n, void *paths,
                            const FSEventStreamEventFlags *flags, const FSEventStreamEventId *ids) {
    (void)stream;
    (void)ids;
    @autoreleasepool {
        MdowWatch *w = (__bridge MdowWatch *)info;
        NSMutableOrderedSet<NSString *> *said = [NSMutableOrderedSet orderedSet];
        bool lost = false;
        for (size_t i = 0; i < n; i++) {
            if (flags[i] & kFSEventStreamEventFlagHistoryDone) continue;
            if (flags[i] & (kFSEventStreamEventFlagMustScanSubDirs | kFSEventStreamEventFlagUserDropped | kFSEventStreamEventFlagKernelDropped)) {
                lost = true;
                continue;
            }
            NSString *path = [NSString stringWithUTF8String:((char **)paths)[i]];
            if (path.length > 1 && [path hasSuffix:@"/"]) path = [path substringToIndex:path.length - 1];
            if (!path) continue;
            for (NSString *name in w->names[path]) [said addObject:name];
            for (NSString *name in w->names[path.stringByDeletingLastPathComponent]) {
                [said addObject:[name stringByAppendingPathComponent:path.lastPathComponent]];
            }
        }
        NSString *window = number(w->window);
        if (lost) ui_mac_happened('l', @[window]);
        if (said.count > 0) ui_mac_happened('w', [@[window] arrayByAddingObjectsFromArray:said.array]);
    }
}

static void let_go(const void *info) { CFRelease(info); }

// Watches exactly these folders, a NUL between them, each on its own; none of them stops the watch.
void blood_mac_watch(uint64_t window, const uint8_t *folders, uint64_t len) {
    if (!g_started) return;
    @autoreleasepool {
        if (!g_watches) g_watches = [NSMutableDictionary dictionary];
        FSEventStreamEventId since = FSEventsGetCurrentEventId();
        MdowWatch *was = g_watches[@(window)];
        [g_watches removeObjectForKey:@(window)];
        if (was) {
            // The new watch starts where this one stops, so nothing in between is missed.
            since = FSEventStreamGetLatestEventId(was->stream);
            FSEventStreamStop(was->stream);
            FSEventStreamInvalidate(was->stream);
            FSEventStreamRelease(was->stream);
        }
        NSMutableDictionary<NSString *, NSMutableArray<NSString *> *> *names = [NSMutableDictionary dictionary];
        for (NSString *name in [ui_mac_str(folders, len) componentsSeparatedByString:@"\0"]) {
            char real[PATH_MAX];
            if (name.length == 0 || !realpath(name.fileSystemRepresentation, real)) continue;
            NSString *path = [NSFileManager.defaultManager stringWithFileSystemRepresentation:real length:strlen(real)];
            if (!names[path]) names[path] = [NSMutableArray array];
            [names[path] addObject:name];
        }
        // A folder inside another watched one is covered by it.
        NSMutableArray<NSString *> *tops = [NSMutableArray array];
        for (NSString *path in names) {
            NSString *up = path;
            bool covered = false;
            while (!covered && up.length > 1) {
                up = up.stringByDeletingLastPathComponent;
                covered = names[up] != nil;
            }
            if (!covered) [tops addObject:path];
        }
        if (tops.count == 0) return;
        MdowWatch *w = [[MdowWatch alloc] init];
        w->window = window;
        w->names = names;
        if (!g_watch_queue) g_watch_queue = dispatch_queue_create("mdow.watch", DISPATCH_QUEUE_SERIAL);
        FSEventStreamContext ctx = { .info = (void *)CFBridgingRetain(w), .release = let_go };
        w->stream = FSEventStreamCreate(NULL, folders_changed, &ctx, (__bridge CFArrayRef)tops, since, 0.05,
                                        kFSEventStreamCreateFlagFileEvents | kFSEventStreamCreateFlagNoDefer);
        if (!w->stream) { CFRelease(ctx.info); return; }
        FSEventStreamSetDispatchQueue(w->stream, g_watch_queue);
        if (!FSEventStreamStart(w->stream)) {
            FSEventStreamInvalidate(w->stream);
            FSEventStreamRelease(w->stream);
            return;
        }
        g_watches[@(window)] = w;
    }
}

// MARK: The app

bool ui_mac_desk_running(void) { return g_started; }

void ui_mac_desk_reopened(void) { ui_mac_happened('a', @[]); }

void ui_mac_desk_quit(void) { ui_mac_happened('q', @[]); }

// Files opened from Finder or dropped on the Dock icon.
void ui_mac_desk_open(NSArray<NSURL *> *urls) {
    NSMutableArray<NSString *> *paths = [NSMutableArray array];
    for (NSURL *url in urls) if (url.isFileURL && url.path.length > 0) [paths addObject:url.path];
    if (paths.count > 0) ui_mac_happened('p', paths);
}

// Finder gives an app /dev/null to write its errors to, and with them would go what a crash says of
// itself. They're kept in ~/Library/Logs, which Console shows, and begun again once there's 1 MB.
static void ui_mac_keep_errors(void) {
    struct stat now, null;
    if (fstat(STDERR_FILENO, &now) != 0 || stat("/dev/null", &null) != 0) return;
    if (!S_ISCHR(now.st_mode) || now.st_rdev != null.st_rdev) return;
    NSString *logs = [NSSearchPathForDirectoriesInDomains(NSLibraryDirectory, NSUserDomainMask, YES).firstObject stringByAppendingPathComponent:@"Logs"];
    NSString *name = NSBundle.mainBundle.infoDictionary[@"CFBundleName"] ?: @"Mdow (Blood)";
    const char *path = [logs stringByAppendingPathComponent:[name stringByAppendingPathExtension:@"log"]].fileSystemRepresentation;
    struct stat old;
    int again = path && stat(path, &old) == 0 && old.st_size > 1000000 ? O_TRUNC : 0;
    int fd = path ? open(path, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC | again, 0600) : -1;
    if (fd < 0) return;
    if (dup2(fd, STDERR_FILENO) >= 0) {
        NSString *version = NSBundle.mainBundle.infoDictionary[@"CFBundleShortVersionString"] ?: @"";
        dprintf(STDERR_FILENO, "-- %s, version %s, process %d\n", NSDate.date.description.UTF8String, version.UTF8String, getpid());
    }
    close(fd);
}

void blood_mac_start(void) {
    if (g_started) return;
    g_started = true;
    @autoreleasepool {
        ui_mac_keep_errors();
        [NSUserDefaults.standardUserDefaults registerDefaults:@{
            // The View menu has the item already; AppKit would add another.
            @"NSFullScreenMenuItemEverywhere": @NO,
            // Mdow opens its last tabs itself. AppKit, finding windows it saved, would hold the first
            // one off the screen until it has tried to, and after a crash ask first whether to.
            @"ApplePersistenceIgnoreState": @YES,
        }];
        (void)NSApplication.sharedApplication;
        g_desk = [[MdowDesk alloc] init];
        [NSDistributedNotificationCenter.defaultCenter addObserver:g_desk
                                                          selector:@selector(themeChanged:)
                                                              name:@"AppleInterfaceThemeChangedNotification"
                                                            object:nil
                                                suspensionBehavior:NSNotificationSuspensionBehaviorDeliverImmediately];
        [NSWorkspace.sharedWorkspace.notificationCenter addObserver:g_desk
                                                           selector:@selector(displayChanged:)
                                                               name:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification
                                                             object:nil];
        [NSNotificationCenter.defaultCenter addObserver:g_desk
                                               selector:@selector(scrollBarsChanged:)
                                                   name:NSPreferredScrollerStyleDidChangeNotification
                                                 object:nil];
        [g_desk themeChanged:nil];
        [g_desk displayChanged:nil];
        [g_desk scrollBarsChanged:nil];
    }
}

// AppKit puts its own quit handler in as the app finishes launching, so this goes in after.
void ui_mac_desk_launched(void) {
    if (!g_started) return;
    [NSAppleEventManager.sharedAppleEventManager setEventHandler:g_desk
                                                     andSelector:@selector(quitAsked:reply:)
                                                   forEventClass:kCoreEventClass
                                                      andEventID:kAEQuitApplication];
}
