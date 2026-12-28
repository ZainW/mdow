// The macOS Keychain for pkg/secrets, making the same SecItem calls as Rust's
// credentials/apple.rs. Adapted from Blood v0.0.25 pkg/ui/desktop/darwin/keychain_darwin.m.
#import <Foundation/Foundation.h>
#import <Security/Security.h>

#include <limits.h>
#include <stdint.h>
#include <string.h>

#define SECRETS_OK          0
#define SECRETS_NOT_FOUND   1
#define SECRETS_DENIED      2
#define SECRETS_INVALID     3
#define SECRETS_TOO_SMALL   4
#define SECRETS_FAILED      5

static void write_message(uint8_t *msg, uint64_t cap, uint64_t *msg_len, NSString *text) {
    if (msg_len == NULL) {
        return;
    }
    *msg_len = 0;
    if (text == nil || msg == NULL || cap == 0) {
        return;
    }
    NSData *data = [text dataUsingEncoding:NSUTF8StringEncoding];
    if (data == nil) {
        return;
    }
    NSUInteger n = data.length;
    if ((uint64_t)n > cap) {
        n = (NSUInteger)cap;
    }
    memcpy(msg, data.bytes, (size_t)n);
    *msg_len = (uint64_t)n;
}

static NSString *key_string(const uint8_t *bytes, uint64_t len) {
    if (len == 0) {
        return @"";
    }
    if (bytes == NULL || len > (uint64_t)NSUIntegerMax || len > (uint64_t)SIZE_MAX) {
        return nil;
    }
    if (memchr(bytes, 0, (size_t)len) != NULL) {
        return nil;
    }
    return [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSUTF8StringEncoding];
}

static NSData *secret_data(const uint8_t *bytes, uint64_t len) {
    if (len == 0) {
        return [NSData data];
    }
    if (bytes == NULL || len > (uint64_t)NSUIntegerMax || len > (uint64_t)SIZE_MAX) {
        return nil;
    }
    return [NSData dataWithBytesNoCopy:(void *)(uintptr_t)bytes length:(NSUInteger)len freeWhenDone:NO];
}

static int32_t record_status(const char *call, OSStatus code, uint8_t *msg, uint64_t cap, uint64_t *msg_len) {
    if (code == errSecSuccess) {
        return SECRETS_OK;
    }
    if (code == errSecUserCanceled || code == errSecAuthFailed || code == errSecInteractionNotAllowed) {
        return SECRETS_DENIED;
    }
    NSString *text;
    if (code == errSecDuplicateItem) {
        text = [NSString stringWithFormat:@"%s failed (errSecDuplicateItem): the keychain holds several items for this service; delete them first", call];
    } else {
        text = [NSString stringWithFormat:@"%s failed (%d)", call, (int)code];
    }
    write_message(msg, cap, msg_len, text);
    return SECRETS_FAILED;
}

static int32_t null_failure(const char *what, uint8_t *msg, uint64_t cap, uint64_t *msg_len) {
    write_message(msg, cap, msg_len, [NSString stringWithUTF8String:what]);
    return SECRETS_FAILED;
}

int32_t blood_secrets_read(
    const uint8_t *svc, uint64_t svc_len,
    const uint8_t *acct, uint64_t acct_len, int32_t exact,
    uint8_t *out, uint64_t out_cap, uint64_t *out_len,
    uint8_t *found, uint64_t found_cap, uint64_t *found_len,
    uint8_t *msg, uint64_t msg_cap, uint64_t *msg_len
) {
    if (out_len == NULL || found_len == NULL) {
        return SECRETS_FAILED;
    }
    *out_len = 0;
    *found_len = 0;
    if (msg_len != NULL) {
        *msg_len = 0;
    }
    @autoreleasepool {
        NSString *service = key_string(svc, svc_len);
        if (service == nil) {
            write_message(msg, msg_cap, msg_len, @"CFStringCreateWithBytes returned null");
            return SECRETS_FAILED;
        }
        NSString *account = nil;
        if (exact) {
            account = key_string(acct, acct_len);
            if (account == nil) {
                write_message(msg, msg_cap, msg_len, @"CFStringCreateWithBytes returned null");
                return SECRETS_FAILED;
            }
        }
        NSMutableDictionary *query = [NSMutableDictionary dictionary];
        query[(__bridge id)kSecClass] = (__bridge id)kSecClassGenericPassword;
        query[(__bridge id)kSecAttrService] = service;
        if (account != nil) {
            query[(__bridge id)kSecAttrAccount] = account;
        }
        query[(__bridge id)kSecReturnData] = @YES;
        query[(__bridge id)kSecReturnAttributes] = @YES;
        query[(__bridge id)kSecMatchLimit] = (__bridge id)kSecMatchLimitOne;

        CFTypeRef result = NULL;
        OSStatus code = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
        if (code == errSecItemNotFound) {
            return SECRETS_NOT_FOUND;
        }
        if (code != errSecSuccess) {
            if (result != NULL) {
                CFRelease(result);
            }
            return record_status("SecItemCopyMatching", code, msg, msg_cap, msg_len);
        }
        if (result == NULL) {
            return SECRETS_NOT_FOUND;
        }
        id obj = (__bridge_transfer id)result;
        if (![obj isKindOfClass:[NSDictionary class]]) {
            return null_failure("SecItemCopyMatching returned an unexpected value", msg, msg_cap, msg_len);
        }
        NSDictionary *found_dict = (NSDictionary *)obj;
        id account_obj = found_dict[(__bridge id)kSecAttrAccount];
        NSString *found_account = [account_obj isKindOfClass:[NSString class]] ? (NSString *)account_obj : @"";
        NSData *account_bytes = [found_account dataUsingEncoding:NSUTF8StringEncoding] ?: [NSData data];
        id data_obj = found_dict[(__bridge id)kSecValueData];
        NSData *data = [data_obj isKindOfClass:[NSData class]] ? (NSData *)data_obj : [NSData data];

        uint64_t need_secret = (uint64_t)data.length;
        uint64_t need_account = (uint64_t)account_bytes.length;
        *out_len = need_secret;
        *found_len = need_account;
        if (need_secret > out_cap || need_account > found_cap) {
            return SECRETS_TOO_SMALL;
        }
        if (need_secret > 0 && out != NULL) {
            memcpy(out, data.bytes, (size_t)need_secret);
        }
        if (need_account > 0 && found != NULL) {
            memcpy(found, account_bytes.bytes, (size_t)need_account);
        }
        return SECRETS_OK;
    }
}

int32_t blood_secrets_write(
    const uint8_t *svc, uint64_t svc_len,
    const uint8_t *acct, uint64_t acct_len,
    const uint8_t *secret, uint64_t secret_len, int32_t exact,
    uint8_t *msg, uint64_t msg_cap, uint64_t *msg_len
) {
    if (msg_len != NULL) {
        *msg_len = 0;
    }
    @autoreleasepool {
        NSString *service = key_string(svc, svc_len);
        if (service == nil) {
            write_message(msg, msg_cap, msg_len, @"CFStringCreateWithBytes returned null");
            return SECRETS_FAILED;
        }
        NSString *account = nil;
        if (exact) {
            account = key_string(acct, acct_len);
        } else {
            account = key_string(acct, acct_len);
        }
        if (account == nil) {
            write_message(msg, msg_cap, msg_len, @"CFStringCreateWithBytes returned null");
            return SECRETS_FAILED;
        }
        NSData *data = secret_data(secret, secret_len);
        if (data == nil) {
            write_message(msg, msg_cap, msg_len, @"CFDataCreate returned null");
            return SECRETS_FAILED;
        }
        NSMutableDictionary *query = [NSMutableDictionary dictionary];
        query[(__bridge id)kSecClass] = (__bridge id)kSecClassGenericPassword;
        query[(__bridge id)kSecAttrService] = service;
        if (exact) {
            query[(__bridge id)kSecAttrAccount] = account;
        }
        NSMutableDictionary *changes = [NSMutableDictionary dictionary];
        if (!exact) {
            changes[(__bridge id)kSecAttrAccount] = account;
        }
        changes[(__bridge id)kSecValueData] = data;

        OSStatus code = SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)changes);
        if (code != errSecItemNotFound) {
            return record_status("SecItemUpdate", code, msg, msg_cap, msg_len);
        }
        NSMutableDictionary *attributes = [NSMutableDictionary dictionary];
        attributes[(__bridge id)kSecClass] = (__bridge id)kSecClassGenericPassword;
        attributes[(__bridge id)kSecAttrService] = service;
        attributes[(__bridge id)kSecAttrAccount] = account;
        attributes[(__bridge id)kSecValueData] = data;
        code = SecItemAdd((__bridge CFDictionaryRef)attributes, NULL);
        return record_status("SecItemAdd", code, msg, msg_cap, msg_len);
    }
}

int32_t blood_secrets_delete(
    const uint8_t *svc, uint64_t svc_len,
    const uint8_t *acct, uint64_t acct_len, int32_t exact,
    uint8_t *msg, uint64_t msg_cap, uint64_t *msg_len
) {
    if (msg_len != NULL) {
        *msg_len = 0;
    }
    @autoreleasepool {
        NSString *service = key_string(svc, svc_len);
        if (service == nil) {
            write_message(msg, msg_cap, msg_len, @"CFStringCreateWithBytes returned null");
            return SECRETS_FAILED;
        }
        NSMutableDictionary *query = [NSMutableDictionary dictionary];
        query[(__bridge id)kSecClass] = (__bridge id)kSecClassGenericPassword;
        query[(__bridge id)kSecAttrService] = service;
        if (exact) {
            NSString *account = key_string(acct, acct_len);
            if (account == nil) {
                write_message(msg, msg_cap, msg_len, @"CFStringCreateWithBytes returned null");
                return SECRETS_FAILED;
            }
            query[(__bridge id)kSecAttrAccount] = account;
        } else {
            query[(__bridge id)kSecMatchLimit] = (__bridge id)kSecMatchLimitAll;
        }
        OSStatus code = SecItemDelete((__bridge CFDictionaryRef)query);
        if (code == errSecItemNotFound) {
            return SECRETS_NOT_FOUND;
        }
        return record_status("SecItemDelete", code, msg, msg_cap, msg_len);
    }
}
