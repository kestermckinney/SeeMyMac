// C interface to SeeMyMac's protocol code (ios/core/src/lib.rs). Keep the two in step.
//
// Every function accepts a null session and then does nothing. Strings passed in are
// UTF-8 and NUL-terminated; strings handed out (SmmEvent.text) belong to the caller,
// who releases them with smm_string_free.

#ifndef SEEMYMAC_H
#define SEEMYMAC_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct SmmSession SmmSession;

enum {
    SMM_EVENT_STAGE = 1,          // text: progress ("Connecting to …")
    SMM_EVENT_CONNECTED = 2,      // width, height; text: the desktop's name
    SMM_EVENT_DISCONNECTED = 3,   // text: why, or null for a clean close; login_rejected
    SMM_EVENT_SESSION_ENDED = 4,  // text: why the server ended the session
    SMM_EVENT_CLIPBOARD = 5,      // text: the Mac's clipboard
};

typedef struct {
    int32_t kind;
    uint32_t width;
    uint32_t height;
    bool login_rejected;
    char *text;
} SmmEvent;

typedef struct {
    uint32_t width;
    uint32_t height;
    uint64_t version;  // bumped on every change; 0 before the first picture
} SmmFrameInfo;

// One log line: level 1 error, 2 warn, 3 info, 4 debug, 5 trace; target is the Rust module.
// Called from any thread; the strings are valid only during the call.
typedef void (*SmmLogSink)(int32_t level, const char *target, const char *message);
// Send log lines (info and up, debug too with `debug`) to `sink`. Only the first call counts.
void smm_init_logging(SmmLogSink sink, bool debug);

SmmSession *smm_vnc_connect(const char *host, uint16_t port, const char *username, const char *password);
// Apple High Performance (macOS 14+ on Apple silicon): the Mac's own screen, decoded on the
// GPU on iOS (see smm_session_copy_hardware_frame).
// RDP (Windows, or a Linux RDP server) for a width x height desktop. username: user,
// DOMAIN\user or user@domain.
SmmSession *smm_rdp_connect(const char *host, uint16_t port, const char *username, const char *password,
                            uint32_t width, uint32_t height, bool audio, bool clipboard);
SmmSession *smm_hp_connect(const char *host, uint16_t port, const char *username, const char *password);
void smm_session_close(const SmmSession *session);
void smm_session_free(SmmSession *session);

bool smm_session_poll_event(const SmmSession *session, SmmEvent *out_event);
void smm_string_free(char *text);

typedef struct {
    uint32_t x;
    uint32_t y;
    uint32_t width;
    uint32_t height;
} SmmRect;

// One changed area: `pixels` points at its top-left pixel in the session's BGRA buffer
// (opaque), rows `bytes_per_row` apart. Valid only during the call.
typedef void (*SmmRectSink)(void *ctx, SmmRect rect, const uint8_t *pixels, size_t bytes_per_row);

SmmFrameInfo smm_session_frame_info(const SmmSession *session);
// Hands each area changed since the last call to `sink`, straight from the session's buffer
// (locked until this returns). With `everything`, or when the picture moved on from
// `since_version` without saying where, the whole picture is handed over. Nothing is when
// the picture is not width x height: make room for the returned size and call again with
// everything = true.
SmmFrameInfo smm_session_upload(const SmmSession *session, uint32_t width, uint32_t height, uint64_t since_version,
                                bool everything, SmmRectSink sink, void *ctx);

// The picture decoded on the GPU, if newer than since_version: a retained BGRA, Metal-compatible
// CVPixelBufferRef the caller releases; `info` (may be null) gets its size and version. NULL when
// there is none (no new picture, or it was decoded in software: use smm_session_upload then).
void *smm_session_copy_hardware_frame(const SmmSession *session, uint64_t since_version, SmmFrameInfo *info);

enum {
    SMM_DECODER_NONE = 0,
    SMM_DECODER_ZRLE = 1,           // VNC, on the CPU
    SMM_DECODER_H264_SOFTWARE = 2,
    SMM_DECODER_HEVC_SOFTWARE = 3,
    SMM_DECODER_H264_GPU = 4,       // VideoToolbox
    SMM_DECODER_HEVC_GPU = 5,
};

typedef struct {
    int32_t decoder;          // SMM_DECODER_*
    float pictures_per_sec;
    float decode_ms;          // time inside the decoder per picture
    float decode_ms_max;
    float behind_ms;          // how long the oldest packet waited for the decoder (High Performance)
    uint32_t dropped;         // times the video fell over 1 s behind and its backlog was dropped
} SmmStats;

// How the picture kept up over the last second or so; older than 2.5 s counts as idle.
SmmStats smm_session_stats(const SmmSession *session);
// Report a submitted Metal version (0 when absent) or an interval's renderer draw count.
void smm_session_trace_frame(const SmmSession *session, uint64_t version, bool report, uint64_t draws);
// Latest session overlay text. Free the result with smm_string_free.
char *smm_session_diagnostics_text(const SmmSession *session);

// buttons: bit 0 left, 1 middle, 2 right, 3/4 scroll up/down, 5/6 scroll left/right.
void smm_session_pointer(const SmmSession *session, uint16_t x, uint16_t y, uint8_t buttons);
void smm_session_key(const SmmSession *session, uint32_t keysym, bool down);
void smm_session_set_clipboard(const SmmSession *session, const char *utf8);

// Apple High Performance only: move the session onto a virtual display of width x height
// pixels. The Mac blanks its own screens and mutes its speakers until the session ends.
void smm_session_use_virtual_display(const SmmSession *session, uint32_t width, uint32_t height);

// The monitors within the picture, in picture pixels, left to right: the screens a VNC server
// reports, or the displays in an Apple High Performance picture of the whole desktop. Writes up
// to `max` to `out` (may be NULL); returns how many there are, 0 when the picture is one monitor
// or the layout isn't known.
uint32_t smm_session_monitors(const SmmSession *session, SmmRect *out, uint32_t max);

// One of the remote computer's displays (Apple High Performance): its id and its place in the
// whole desktop, in backing pixels.
typedef struct {
    uint32_t id;
    uint32_t x;
    uint32_t y;
    uint32_t width;
    uint32_t height;
} SmmDisplay;

// Apple High Performance: every display the Mac has, in its layout order. Writes up to `max` to
// `out` (may be NULL) and the id of the display the picture shows to `showing` (may be NULL; 0:
// all of them, or not known); returns how many there are (0 for VNC and RDP).
uint32_t smm_session_displays(const SmmSession *session, SmmDisplay *out, uint32_t max, uint32_t *showing);

// Apple High Performance: stream display `id`, or all of them combined into one picture (0).
void smm_session_show_display(const SmmSession *session, uint32_t id);

// The app's built-in Tailscale node (ios/tailnet, tailnet.h). Once set, connections to the peers
// it resolves go through it; set NULL to stop. The struct is copied.
typedef struct {
    char *(*resolve)(char *host);                                // tailnet IP or NULL; freed with free
    int (*dial_tcp)(char *host, int port, int timeout_ms);       // loopback port, or -1
    int (*udp_relay)(int tail_port, char *peer, int peer_port);  // loopback port, or -1
    void (*udp_close)(int port);
    char *(*last_error)(void);                                   // freed with free
    void (*free)(char *p);
} SmmTailnet;
void smm_tailnet_set(const SmmTailnet *tailnet);

// X11 keysym for one typed character or a named key ("enter", "backspace", "left", "f1"…); 0 if none.
uint32_t smm_keysym(const char *key);

#ifdef __cplusplus
}
#endif

#endif
