#ifndef OPENLESS_IME_H
#define OPENLESS_IME_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct OpenlessImeHandle OpenlessImeHandle;
uint32_t openless_ime_abi_version(void);
OpenlessImeHandle *openless_ime_create(void);
void openless_ime_destroy(OpenlessImeHandle *handle);
char *openless_ime_validate_json(const OpenlessImeHandle *handle, const char *request);
void openless_ime_free_string(char *value);
uint32_t openless_ime_last_error_code(void);
#ifdef __cplusplus
}
#endif
#endif
