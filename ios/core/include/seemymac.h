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

void smm_init_logging(void);

SmmSession *smm_vnc_connect(const char *host, uint16_t port, const char *username, const char *password);
void smm_session_close(const SmmSession *session);
void smm_session_free(SmmSession *session);

bool smm_session_poll_event(const SmmSession *session, SmmEvent *out_event);
void smm_string_free(char *text);

SmmFrameInfo smm_session_frame_info(const SmmSession *session);
// BGRA, rows packed at width * 4 bytes. False (nothing copied) unless dst_len == width * height * 4.
bool smm_session_copy_frame(const SmmSession *session, uint8_t *dst, size_t dst_len, SmmFrameInfo *info);

// buttons: bit 0 left, 1 middle, 2 right, 3/4 scroll up/down, 5/6 scroll left/right.
void smm_session_pointer(const SmmSession *session, uint16_t x, uint16_t y, uint8_t buttons);
void smm_session_key(const SmmSession *session, uint32_t keysym, bool down);
void smm_session_set_clipboard(const SmmSession *session, const char *utf8);

// X11 keysym for one typed character or a named key ("enter", "backspace", "left", "f1"…); 0 if none.
uint32_t smm_keysym(const char *key);

#ifdef __cplusplus
}
#endif

#endif
