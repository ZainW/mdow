// The Keychain calls are only made on macOS; the other systems link these stubs so the
// package's FFI symbols are always satisfied.
#include <stddef.h>
#include <stdint.h>

int32_t blood_secrets_read(
    const uint8_t *svc, uint64_t svc_len,
    const uint8_t *acct, uint64_t acct_len, int32_t exact,
    uint8_t *out, uint64_t out_cap, uint64_t *out_len,
    uint8_t *found, uint64_t found_cap, uint64_t *found_len,
    uint8_t *msg, uint64_t msg_cap, uint64_t *msg_len
) {
    (void)svc; (void)svc_len; (void)acct; (void)acct_len; (void)exact;
    (void)out; (void)out_cap; (void)found; (void)found_cap;
    (void)msg; (void)msg_cap;
    if (out_len != NULL) *out_len = 0;
    if (found_len != NULL) *found_len = 0;
    if (msg_len != NULL) *msg_len = 0;
    return 5;
}

int32_t blood_secrets_write(
    const uint8_t *svc, uint64_t svc_len,
    const uint8_t *acct, uint64_t acct_len,
    const uint8_t *secret, uint64_t secret_len, int32_t exact,
    uint8_t *msg, uint64_t msg_cap, uint64_t *msg_len
) {
    (void)svc; (void)svc_len; (void)acct; (void)acct_len;
    (void)secret; (void)secret_len; (void)exact; (void)msg; (void)msg_cap;
    if (msg_len != NULL) *msg_len = 0;
    return 5;
}

int32_t blood_secrets_delete(
    const uint8_t *svc, uint64_t svc_len,
    const uint8_t *acct, uint64_t acct_len, int32_t exact,
    uint8_t *msg, uint64_t msg_cap, uint64_t *msg_len
) {
    (void)svc; (void)svc_len; (void)acct; (void)acct_len;
    (void)exact; (void)msg; (void)msg_cap;
    if (msg_len != NULL) *msg_len = 0;
    return 5;
}
