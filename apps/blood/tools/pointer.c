// A mouse for a compositor nobody sits at (wlr-virtual-pointer), so that a check can point, click and
// scroll as a hand does. Steps run in order:
//   move X Y          to a place, in points of a screen WIDTH x HEIGHT (first two arguments)
//   click             presses and lets go
//   fingers DY HZ S   two fingers on a touchpad: DY points a event, HZ events a second, for S seconds
//   wheel N HZ        N notches of a wheel, down (up when negative)
//   sleep S
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <wayland-client.h>
#include "pointer-protocol.h"

static struct zwlr_virtual_pointer_manager_v1 *manager;
static struct wl_seat *seat;

static void global(void *d, struct wl_registry *r, uint32_t name, const char *kind, uint32_t v) {
    (void)d; (void)v;
    if (!strcmp(kind, zwlr_virtual_pointer_manager_v1_interface.name))
        manager = wl_registry_bind(r, name, &zwlr_virtual_pointer_manager_v1_interface, 1);
    else if (!strcmp(kind, wl_seat_interface.name))
        seat = wl_registry_bind(r, name, &wl_seat_interface, 1);
}
static void gone(void *d, struct wl_registry *r, uint32_t name) { (void)d; (void)r; (void)name; }
static const struct wl_registry_listener listener = { global, gone };

static struct timespec at;
static uint32_t now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint32_t)(t.tv_sec * 1000 + t.tv_nsec / 1000000);
}
// Keeps to the clock rather than sleeping between events, so that a late one isn't followed by late ones.
static void rest(double s) {
    long ns = (long)(s * 1e9) + at.tv_nsec;
    at.tv_sec += ns / 1000000000;
    at.tv_nsec = ns % 1000000000;
    clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &at, NULL);
}

int main(int n, char **a) {
    struct wl_display *d = wl_display_connect(NULL);
    if (!d || n < 3) { fprintf(stderr, "pointer: no compositor, or no size\n"); return 1; }
    wl_registry_add_listener(wl_display_get_registry(d), &listener, NULL);
    wl_display_roundtrip(d);
    if (!manager) { fprintf(stderr, "pointer: the compositor has no virtual pointers\n"); return 1; }
    struct zwlr_virtual_pointer_v1 *p = zwlr_virtual_pointer_manager_v1_create_virtual_pointer(manager, seat);
    uint32_t w = (uint32_t)atoi(a[1]), h = (uint32_t)atoi(a[2]);
    clock_gettime(CLOCK_MONOTONIC, &at);
    for (int i = 3; i < n; i++) {
        const char *s = a[i];
        if (!strcmp(s, "move") && i + 2 < n) {
            zwlr_virtual_pointer_v1_motion_absolute(p, now(), (uint32_t)atoi(a[i + 1]), (uint32_t)atoi(a[i + 2]), w, h);
            zwlr_virtual_pointer_v1_frame(p);
            i += 2;
        } else if (!strcmp(s, "click")) {
            for (int down = 1; down >= 0; down--) {
                zwlr_virtual_pointer_v1_button(p, now(), 0x110, (uint32_t)down);
                zwlr_virtual_pointer_v1_frame(p);
                wl_display_flush(d);
                rest(0.03);
            }
        } else if (!strcmp(s, "fingers") && i + 3 < n) {
            double dy = atof(a[i + 1]), hz = atof(a[i + 2]);
            for (int k = (int)(atof(a[i + 3]) * hz); k > 0; k--) {
                zwlr_virtual_pointer_v1_axis_source(p, WL_POINTER_AXIS_SOURCE_FINGER);
                zwlr_virtual_pointer_v1_axis(p, now(), WL_POINTER_AXIS_VERTICAL_SCROLL, wl_fixed_from_double(dy));
                zwlr_virtual_pointer_v1_frame(p);
                wl_display_flush(d);
                rest(1.0 / hz);
            }
            zwlr_virtual_pointer_v1_axis_source(p, WL_POINTER_AXIS_SOURCE_FINGER);
            zwlr_virtual_pointer_v1_axis_stop(p, now(), WL_POINTER_AXIS_VERTICAL_SCROLL);
            zwlr_virtual_pointer_v1_frame(p);
            i += 3;
        } else if (!strcmp(s, "wheel") && i + 2 < n) {
            int k = atoi(a[i + 1]), one = k < 0 ? -1 : 1;
            for (; k != 0; k -= one) {
                zwlr_virtual_pointer_v1_axis_source(p, WL_POINTER_AXIS_SOURCE_WHEEL);
                zwlr_virtual_pointer_v1_axis_discrete(p, now(), WL_POINTER_AXIS_VERTICAL_SCROLL, wl_fixed_from_int(15 * one), one);
                zwlr_virtual_pointer_v1_frame(p);
                wl_display_flush(d);
                rest(1.0 / atof(a[i + 2]));
            }
            i += 2;
        } else if (!strcmp(s, "sleep") && i + 1 < n) {
            rest(atof(a[++i]));
        } else {
            fprintf(stderr, "pointer: no step %s\n", s);
            return 1;
        }
        if (wl_display_roundtrip(d) < 0) return 1;
    }
    zwlr_virtual_pointer_v1_destroy(p);
    wl_display_roundtrip(d);
    return 0;
}
