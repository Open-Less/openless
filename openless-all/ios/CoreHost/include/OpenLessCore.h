#ifndef OPENLESS_IOS_CORE_H
#define OPENLESS_IOS_CORE_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef void (*OLCoreEvent)(uint64_t context, const uint8_t *json, size_t length);
typedef void (*OLCorePCM)(uint64_t context, const char *session, const uint8_t *pcm, size_t length);
uint64_t ol_ios_create(const uint8_t *json, size_t length, OLCoreEvent event, OLCorePCM audio, uint64_t context);
int32_t ol_ios_command(uint64_t host, const uint8_t *json, size_t length);
int32_t ol_ios_reply(uint64_t host, const uint8_t *json, size_t length);
int32_t ol_ios_feed_pcm(uint64_t host, const char *session, const uint8_t *pcm, size_t length);
void ol_ios_destroy(uint64_t host);
uint32_t ol_ios_contract_version(void);
size_t ol_ios_last_error(uint8_t *buf, size_t cap);
#ifdef __cplusplus
}
#endif
#endif
