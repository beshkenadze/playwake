//
//  playwake_core.h
//  C ABI of the portable Rust protocol core (ios-core crate).
//
//  Every string is UTF-8 and NUL terminated. String pointers returned by
//  `pw_*` functions are owned by the caller and must be released with
//  `pw_free_string`. Event callbacks receive a pointer that is only valid
//  for the duration of the call.
//

#ifndef PLAYWAKE_CORE_H
#define PLAYWAKE_CORE_H

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*pw_emit)(const char *json);

const char *pw_core_version(void);

/// Points the shared session and cache code at the app's state directory.
int32_t pw_init(const char *session_path);

/// Moves the state an older build kept in `old_dir` next to the session file,
/// once. Returns how many files stayed unread in `old_dir`, or -1 on failure.
int32_t pw_migrate_state(const char *old_dir);

void pw_free_string(char *pointer);

/// Restores a saved refresh token and emits `account` or `signedOut`.
void pw_restore(pw_emit callback);

/// Starts the Microsoft device-code flow. Emits `device`, then `account`
/// and `done`, or `error` and `done`.
void pw_sign_in(pw_emit callback);
void pw_cancel_sign_in(void);
void pw_sign_out(pw_emit callback);

void pw_consoles(pw_emit callback);
/// Emits `cloud` with the games in letter order, cached first when there is
/// a cached list.
void pw_cloud_catalog(pw_emit callback);
/// The positions in `names_json` (a JSON array of strings) that fuzzily
/// match `query`, best first, as a JSON array; all of them for "".
char *pw_library_search(const char *names_json, const char *query);
/// The position in `names_json` (names in letter order) of the first name of
/// the next (`direction` 1) or previous (-1) letter; `position` if none.
size_t pw_library_letter_jump(const char *names_json, size_t position, int32_t direction);

/// Reserves and provisions a stream. Emits `status`, then `ready` (with the
/// STUN list and heartbeat interval), then `done`.
void pw_stream_home(pw_emit callback, size_t console_index, uint32_t height);
void pw_stream_cloud(pw_emit callback, const char *game_id, uint32_t height);
void pw_stop(void);

char *pw_sdp(const char *offer);
int32_t pw_audio_video_sync(void);
int32_t pw_set_audio_video_sync(int32_t on);
char *pw_ice_answer_set(uint64_t session);
char *pw_ice_gathered(uint64_t session, const char *candidates_json);
void pw_keepalive(void);

char *pw_xbox_channels(void);
int32_t pw_is_h264_baseline(const char *profile_level_id);
/// The shared preferences as JSON (free with pw_free_string), and changes to them: 0 on success.
char *pw_preferences(void);
int32_t pw_update_preferences(const char *patch);
/// Takes in settings the app kept itself (session_store::OldSettings as JSON); 0 once saved.
int32_t pw_adopt_old_settings(const char *old);
/// What the settings offer, as JSON; free with pw_free_string.
char *pw_settings_choices(void);
int32_t pw_set_stream_shortcut(uint32_t action, uint32_t key, bool shift);
bool pw_stream_shortcut_available(uint32_t action, bool first_frame);
uint32_t pw_stream_shortcut_hid_key(uint16_t usage);
/// The width and height of the Xbox stream `height` pixels high.
void pw_xbox_dimensions(uint32_t height, uint32_t *width, uint32_t *height_out);
uint32_t pw_next_xbox_bitrate(uint32_t current, int32_t steps);
uint32_t pw_next_pc_bitrate(uint32_t current, int32_t steps);
uint32_t pw_xbox_fps(void);
uint32_t pw_pacing_queue_limit(void);
int32_t pw_frame_pacing(void);
int32_t pw_set_frame_pacing(int32_t smoothest);
/// Writes how many old frames to drop; returns 1 when the next frame is shown.
int32_t pw_pacing_tick(uint32_t queued, int32_t smoothest, double stream_fps, double display_hz, double waited_ms,
                       uint32_t *drop);
int32_t pw_is_stall(double gap_ms, double stream_fps);
uint32_t pw_interpolation_source_fps(void);
bool pw_interpolation_refresh_supported(uint32_t source_fps, double display_hz);
typedef struct { double real; double midpoint; } pw_interpolation_timing;
pw_interpolation_timing pw_interpolation_times(double received, double previous_received, double previous_display,
                                               uint32_t source_fps, int32_t fast_refresh);
char *pw_munge_offer(const char *sdp, uint32_t bitrate, int capture);
char *pw_handshake(uint32_t width, uint32_t height);
int32_t pw_is_handshake_ack(const char *json);

/// Writes the packet into `out` and returns its length. If `out` is too
/// small, nothing is written and the required capacity is returned.
/* How often an Xbox stream sends the pad state, in ms (`requested`, a lab
 * run's, from 1 to 16, else the core's), and the least gap between packets. */
uint32_t pw_input_interval_ms(uint32_t requested);
double pw_input_min_gap_ms(void);
size_t pw_input_packet(uint32_t sequence, double time, uint16_t buttons,
                       int16_t lx, int16_t ly, int16_t rx, int16_t ry,
                       uint16_t lt, uint16_t rt,
                       uint8_t *out, size_t capacity);
size_t pw_connect_packet(double start_time, uint8_t *out, size_t capacity);

/* Stream-input route shared with the SteamOS worker: View+Menu tap opens the
 * stream menu, menu keys are reported instead of sent, Guide pulse on close. */
typedef struct pw_route pw_route;
typedef struct {
    int16_t axes[4];
    uint16_t buttons;
    uint16_t lt;
    uint16_t rt;
} pw_pad;
enum {
    PW_ROUTE_MENU_OPENED = 1 << 0,
    PW_ROUTE_MENU_CLOSED = 1 << 1,
    PW_ROUTE_KEY_PREVIOUS = 1 << 2,
    PW_ROUTE_KEY_NEXT = 1 << 3,
    PW_ROUTE_KEY_ACTIVATE = 1 << 4,
    PW_ROUTE_KEY_BACK = 1 << 5,
    /* View+Menu+LB+RB ends the stream; View+LB+RB+X steps the statistics. */
    PW_ROUTE_QUIT = 1 << 6,
    PW_ROUTE_STATS = 1 << 7,
};
/* The wire bit of the button the core labels `label` ("A", "LB"…), 0 for none. */
uint16_t pw_button_bit(const char *label);
/* The chords: 0 opens the stream menu, 1 ends the stream, 2 steps the statistics. */
uint16_t pw_route_chord(uint32_t chord);
/* A chord's buttons as help names them; free with pw_free_string. */
char *pw_chord_label(uint16_t mask);
pw_route *pw_route_new(void);
void pw_route_free(pw_route *route);
/* Rewrites `pad` with what may reach the console; returns PW_ROUTE_* bits. */
uint32_t pw_route_input(pw_route *route, pw_pad *pad, double now_ms);
uint32_t pw_route_open(pw_route *route);
uint32_t pw_route_close(pw_route *route, bool guide);

/* Menus driven by a controller (core/src/menu.rs), the same as on SteamOS:
 * the keys a pad's state gives, and where the selection goes. */
enum {
    PW_KEY_UP, PW_KEY_DOWN, PW_KEY_LEFT, PW_KEY_RIGHT, PW_KEY_ACCEPT, PW_KEY_BACK,
    PW_KEY_QUIT, PW_KEY_SEARCH, PW_KEY_PREVIOUS_LETTER, PW_KEY_NEXT_LETTER,
    PW_KEY_SETTINGS, PW_KEY_REFRESH, PW_KEY_PREVIOUS_TAB, PW_KEY_NEXT_TAB,
};
typedef struct pw_menu_pad pw_menu_pad;
typedef struct {
    uint32_t group;
    uint32_t index;
} pw_focus;
pw_menu_pad *pw_menu_pad_new(void);
void pw_menu_pad_free(pw_menu_pad *keys);
/* The next state only primes: a button still held presses nothing. */
void pw_menu_pad_reset(pw_menu_pad *keys);
/* Writes the PW_KEY_* codes `pad` gives into `out` (at most `capacity`) and
 * returns how many; a held direction repeats. Call it every input tick. */
size_t pw_menu_pad_feed(pw_menu_pad *keys, const pw_pad *pad, double now_ms, uint8_t *out, size_t capacity);
/* Moves `focus` for `key` over `groups` groups shown top to bottom,
 * `counts[i]` items in rows of `columns[i]`; Up or Down into a group with
 * `row_starts[i]` reaches the start of a row. `row_starts` may be NULL. */
void pw_menu_step(const uint32_t *counts, const uint32_t *columns, const bool *row_starts, size_t groups,
                  pw_focus *focus, uint8_t key);

/* The stream menu: what the client and the stream offer, the item codes
 * shown in order (returns how many, at most `capacity`), and an item's
 * English title (free with pw_free_string). */
typedef struct pw_menu_offers {
    bool pc;
    bool statistics;
    bool mouse;
    bool touch;
    bool controls;
} pw_menu_offers;
size_t pw_stream_menu(pw_menu_offers offers, uint32_t *out, size_t capacity);
char *pw_stream_menu_title(uint32_t item, bool pc);

/* PCs with Sunshine (GameStream), from the same core as on SteamOS. */

/// Emits `pcs` with the PCs (`state`: paired, unpaired or offline) and the
/// apps of the paired ones, then `pcs` again as their covers arrive. PC
/// failures come as `pcError`, which leaves a running stream alone.
void pw_pc_catalog(pw_emit callback);
/// Whether a PC is paired, from the saved pairings alone (no network).
bool pw_pc_has_paired(void);
/// Remembers the PC at `address` (one the network search misses) once
/// Sunshine answers there, then emits `pcs`; `pcError` otherwise.
void pw_pc_add(pw_emit callback, const char *address);
/* Null on success; free an error message with pw_free_string. */
char *pw_pc_edit(const char *id, const char *name, const char *address);
char *pw_pc_forget(const char *id);
/// Pairs with the unpaired PC at `address`: emits `pcPin` with the PIN to
/// enter in Sunshine, then `pcPaired` or `error`.
void pw_pc_pair(pw_emit callback, const char *address);
/// Ends the game `game_id` (`id` from `pcs`) on its PC, as the core decides,
/// then emits `pcs` again; `pcError` if it cannot.
void pw_pc_quit(pw_emit callback, const char *game_id);
/// One encoded frame: `data` holds 4-byte length-prefixed NAL units; a key
/// frame also brings its `count` parameter sets. Valid for the call only.
typedef void (*pw_pc_video)(const uint8_t *data, size_t length, const uint8_t *const *sets,
                            const size_t *set_lengths, size_t count, bool hevc, bool key);
/// What the device shows and what the user set for PC streams; 0 is Auto.
typedef struct {
    /// The screen in pixels, either orientation, and the most frames a second it shows.
    uint32_t screen_width;
    uint32_t screen_height;
    uint32_t screen_fps;
    /// The device decodes HEVC, 10-bit too, in hardware.
    bool hevc;
    /// The screen shows HDR.
    bool hdr_screen;
    /// The stream height (720, 1080 or 1440), rate (60 or 120) and bitrate in Mbit/s.
    uint32_t height;
    uint32_t fps;
    uint32_t bitrate_mbps;
    /// The user turned HDR off.
    bool hdr_off;
    bool frame_interpolation;
    bool interpolation_native_size;
} pw_pc_options;
/// A PC stream: size, rate, bitrate, codec and HDR.
typedef struct {
    uint32_t width;
    uint32_t height;
    uint32_t fps;
    uint32_t bitrate_kbps;
    bool hevc;
    bool hdr;
} pw_panel;
/// The stream `options` get from a PC that encodes HEVC and HDR. HEVC where
/// the device decodes it, else H.264; HDR with HEVC on an HDR screen unless
/// turned off. The size is the screen's in its shape or the set height, the
/// width a multiple of 8 and at most 4096 for H.264 or 8192 for HEVC, the
/// height even, the rate never above the screen's. Auto bitrate follows
/// Moonlight's default for the size and rate, at most 100 Mbit/s; a set one
/// is within 5 to 150. Null options: all Auto on an unknown screen.
pw_panel pw_pc_panel(const pw_pc_options *options);
/// Whether a PC stream that ended with an error starts again, the pause
/// before each try and the play time that renews the tries, in ms, and what
/// shows while try `attempt` waits (free with pw_free_string).
bool pw_pc_tries_again(bool had_video, uint32_t retries, bool asks);
uint64_t pw_pc_retry_pause_ms(void);
uint64_t pw_pc_retry_stable_ms(void);
char *pw_pc_retry_status(uint32_t attempt);
/// Streams the app with this `id` (from `pcs`) in the mode `options` get
/// from its PC (as `pw_pc_panel`, with what that PC encodes). `end_other`:
/// the app the user agreed to end, from `pcEnded`'s `other`, or 0. Returns
/// the stream's session, or 0 when it cannot start (`pcError` says why).
/// Emits `status`, `pcStreaming` (`hevc`, `hdr`, `width`, `height`, `fps`,
/// `bitrateKbps`), `pcHdr` and `pcEnded`, each with its `session`. `pcHdr`
/// has `hdr`, whether the host sends HDR now, and `mastering` (24 bytes) and
/// `light` (4 bytes) for kCVImageBufferMasteringDisplayColorVolumeKey and
/// kCVImageBufferContentLightLevelInfoKey, or null. `pcEnded` has `other`
/// (`app`, `name`) when the PC runs another app that the start may not end.
/// `video` is called on the stream's own thread. The speaker takes the
/// sound with `pw_pc_sound`.
uint64_t pw_pc_stream(pw_emit callback, const char *game_id, const pw_pc_options *options, uint32_t end_other,
                      pw_pc_video video);
/// Writes the next 5 ms of the PC stream's sound into `buffer`: returns the
/// length of an Opus packet (48 kHz stereo) to decode and play, 0 when the
/// decoder conceals a lost packet (decode no data), or -1 for 5 ms of silence
/// (also without a stream). Call it each time the speaker has room for 5 ms
/// more, from one thread: the speaker's clock paces the sound.
int32_t pw_pc_sound(uint8_t *buffer, size_t capacity);
/// One stream's numbers, for a PC stream and an Xbox stream alike
/// (`gamestream::StreamStats`). Counts run from the start of the stream; a
/// time below zero is not known for the stream.
typedef struct {
    uint32_t width;          /* the stream's picture; 0 not known */
    uint32_t height;
    uint32_t fps;            /* the frame rate the host was asked for; 0 not known */
    uint32_t codec;          /* 0 not known, 1 H.264, 2 HEVC, 3 AV1 */
    uint32_t hdr;            /* 1 when the host sends HDR now */
    float received_fps;      /* frames that arrived whole */
    float decoded_fps;
    float shown_fps;
    float bitrate_mbps;
    float requested_mbps;    /* the bitrate the host was asked for; 0 not known */
    float loss_percent;      /* packets lost over the last second */
    float jitter_ms;
    float rtt_ms;
    float host_ms;           /* host: capture to send */
    /* The client's time from arrival to the screen, in parts that the core
     * adds up: jitter buffer, decoder, hand-off to the renderer, submit to
     * the screen's layer, wait for the screen. */
    float jitter_buffer_ms;
    float decode_ms;
    float hold_ms;
    float submit_ms;
    float present_ms;
    float audio_buffer_ms;   /* sound waiting to play */
    uint32_t network;        /* 0 unknown, 1 Wi-Fi, 2 Ethernet, 3 cellular */
    uint64_t packets;
    uint64_t packets_lost;
    uint64_t packets_recovered;
    uint64_t frames_lost;
    uint64_t audio_late;
    uint64_t audio_concealed;
    uint64_t audio_skipped;
    uint32_t lanczos_width;   /* output size of the last enlarged frame, 0 when inactive */
    uint32_t lanczos_height;
} pw_stream_stats;
/// The size of `pw_stream_stats` in the core, to check this header against.
size_t pw_stream_stats_size(void);
/// Fills `out` with each field's number, counting from 1 in order: for the
/// app's tests, to check this header against the core field by field.
void pw_stream_stats_probe(pw_stream_stats *out);
/// The `codec` of `pw_stream_stats` for the codec WebRTC names, as
/// `video/H264`; 0 for one the core does not know.
uint32_t pw_video_codec(const char *webrtc_name);
/// The statistics overlay's pills for `stats`, as a JSON array of strings.
/// Free with `pw_free_string`.
char *pw_stats_pills(const pw_stream_stats *stats);
/// Packets lost of those sent over an interval, from how many were lost and
/// received in it; counts that went back show no loss.
float pw_loss_percent(double lost, double received);
/// The compact statistics overlay's one line for `stats`. Free with
/// `pw_free_string`.
char *pw_stats_compact(const pw_stream_stats *stats);
/// One log line: what changed from `before` to `now`, and the numbers now.
/// Free with `pw_free_string`.
char *pw_stats_log(const pw_stream_stats *now, const pw_stream_stats *before);
/// Fills `out` with the PC stream's numbers now; `decoded` and `shown` are the
/// frames the player decoded and showed so far. False without a stream.
bool pw_pc_stats(uint64_t decoded, uint64_t shown, pw_stream_stats *out);
/// Sends a routed pad state (after `pw_route_input`) to the PC stream.
void pw_pc_gamepad(const pw_pad *pad);
/// Ends the PC stream, also one still launching, and waits up to 3 s for its
/// thread: after it returns no frame or sound of it arrives. `pcEnded` follows.
void pw_pc_stop(void);

/* Keyboard, mouse and touch for the current stream: a PC gets them as
 * GameStream input; without one they become a gamepad that the Xbox stream
 * mixes in with `pw_input_pad`. While a route's menu is open (from the
 * moment the route reports MENU_OPENED) input calls change nothing.
 * Safe from any thread. */
enum {
    PW_INPUT_GAME = 0,      /* mouse: relative motion, pointer captured */
    PW_INPUT_DESKTOP = 1,   /* mouse: absolute position over the video */
    PW_INPUT_TRACKPAD = 2,  /* touch: trackpad gestures */
    PW_INPUT_DIRECT = 3,    /* touch: the finger touches the video */
};
enum {
    PW_INPUT_BUTTON_LEFT = 0,
    PW_INPUT_BUTTON_RIGHT = 1,
    PW_INPUT_BUTTON_MIDDLE = 2,
    PW_INPUT_BUTTON_X1 = 3,
    PW_INPUT_BUTTON_X2 = 4,
};
enum {
    PW_INPUT_PHASE_BEGAN = 0,
    PW_INPUT_PHASE_MOVED = 1,
    PW_INPUT_PHASE_ENDED = 2,
    PW_INPUT_PHASE_CANCELLED = 3,
};
enum {
    PW_INPUT_SHOW_KEYBOARD = 1 << 0,
};
/* Where a key or button comes from: the host hears it let go only once no
 * source holds it. */
enum {
    PW_INPUT_SOURCE_KEYBOARD = 0,
    PW_INPUT_SOURCE_MOUSE = 1,
    PW_INPUT_SOURCE_PANEL = 2,  /* the on-screen key bar and keyboard */
};
enum {
    PW_INPUT_CHAR_SHIFT = 1 << 16,
};
/// Sets the mouse mode (GAME, DESKTOP) or the touch mode (TRACKPAD, DIRECT);
/// a change lets go of everything held.
void pw_input_mode(uint32_t mode);
/// A key by HID usage from a PW_INPUT_SOURCE_*; only the keyboard page 0x07 is taken.
void pw_input_key(uint32_t source, uint16_t usage_page, uint16_t usage, bool down);
/// The HID usage that types the Unicode scalar `c` on a US keyboard, with
/// PW_INPUT_CHAR_SHIFT if it takes Shift; 0 for none.
uint32_t pw_input_char_usage(uint32_t c);
/// Types UTF-8 text on a PC.
void pw_input_text(const char *text);
/// Relative motion in host pixels, `dy` positive down; a PC in DESKTOP mode ignores it.
void pw_input_mouse_move(float dx, float dy);
/// The pointer over the video, 0…1 from its top left; only a PC in DESKTOP mode takes it.
void pw_input_mouse_position(float x, float y);
/// A PW_INPUT_BUTTON_* from a PW_INPUT_SOURCE_*.
void pw_input_mouse_button(uint32_t source, uint32_t button, bool down);
/// Wheel notches, fractions allowed: `dy` positive scrolls up, `dx` right.
void pw_input_scroll(float dx, float dy);
/// The touch surface in points, for trackpad distances.
void pw_input_surface(float width, float height);
/// One touch (`phase` a PW_INPUT_PHASE_*, `now_ms` monotonic). TRACKPAD: `x`, `y`
/// 0…1 over the surface, the core reads gestures. DIRECT: 0…1 over the video; a
/// PC without touch gets the left button there. ENDED carries the last point.
/// Returns PW_INPUT_SHOW_KEYBOARD when three fingers ask for the keyboard.
uint32_t pw_input_touch(uint32_t id, uint32_t phase, float x, float y, float pressure, double now_ms);
/// Lets go of every key and button, from every source: on focus loss.
void pw_input_release_all(void);
/// Whether the PC stream takes touches; false without one.
bool pw_input_host_supports_touch(void);
/// Mixes the keyboard and mouse, as a gamepad, and the on-screen pad into
/// `pad`; call it each input tick before `pw_route_input`.
void pw_input_pad(pw_pad *pad, double now_ms);

/* The on-screen pad over the stream. Its layout is JSON (`Layout` in
 * core/src/input/overlay.rs); points are over the surface the pad covers.
 * Its pad state joins in `pw_input_pad`; its keys and mouse buttons go to a
 * PC from PW_INPUT_SOURCE_PANEL. Safe from any thread. */
enum {
    PW_OVERLAY_HAPTIC = 1 << 0,  /* a control was newly pressed */
};
typedef struct {
    bool pressed;
    float x;  /* a stick's lean or the d-pad's direction, -1…1, y down; a trigger's press 0…1 */
    float y;
} pw_look;
/// Puts `json` in use (the default pad if it is no layout) and returns the layout
/// in use, values in range; lets go of every finger. Free with pw_free_string.
char *pw_overlay_set_layout(const char *json);
/// `json` with values in range (the default pad if it is no layout). Free with pw_free_string.
char *pw_overlay_normalize(const char *json);
/// What an element's `size` is a fraction of on a `width` by `height` surface.
float pw_overlay_unit(float width, float height);
/// The default pad as JSON. Free with pw_free_string.
char *pw_overlay_default_layout(void);
/// The surface in points; a new size lets go of every finger.
void pw_overlay_surface(float width, float height);
/// The element at a point of the surface, or -1.
int32_t pw_overlay_hit(float x, float y);
/// One finger (`phase` a PW_INPUT_PHASE_*, `pressure` 0…1, 0 without force
/// sensing). Returns PW_OVERLAY_* bits.
uint32_t pw_overlay_touch(uint32_t id, uint32_t phase, float x, float y, float pressure);
/// How the element at `index` looks now.
void pw_overlay_look(uint32_t index, pw_look *look);
/// Lets go of every finger, as the pad hides; they stay out until they lift.
void pw_overlay_release(void);
/// `json` with element `index` of a `width` by `height` surface's orientation
/// centred at `x`, `y` (0…1) with diameter `size`, kept on the surface. Free with pw_free_string.
char *pw_overlay_place(const char *json, float width, float height, uint32_t index, float x, float y, float size);
/// `json` with the pad's opacity, 0.1…1. Free with pw_free_string.
char *pw_overlay_opacity(const char *json, float opacity);

#ifdef __cplusplus
}
#endif

#endif /* PLAYWAKE_CORE_H */
