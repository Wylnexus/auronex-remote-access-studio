/* Auronex Core SDK — C ABI v1 (skeleton, not shipped).
 * Copyright (c) 2026 Wylnexus. Auronex Proprietary License (see LICENSE).
 * Commercial SDK use requires a separate EULA (docs/SDK_EULA_DRAFT.md).
 *
 * Design rules:
 * - All handles are opaque pointers owned by the core; release via auronex_*_free.
 * - Secrets are passed only as transient pointers and are wiped by the caller
 *   immediately after the call; the core never caches plaintext credentials.
 * - Return codes are stable int32 values; error messages are category-only.
 * - Host key trust, MFA responses and credential lookup are supplied by host
 *   callbacks (no global state, no automatic trust).
 */
#ifndef AURONEX_CORE_V1_H
#define AURONEX_CORE_V1_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define AURONEX_CORE_ABI_VERSION 1

typedef struct AuronexRuntime AuronexRuntime;
typedef struct AuronexSshManager AuronexSshManager;
typedef struct AuronexSession AuronexSession;
typedef struct AuronexSftpManager AuronexSftpManager;

typedef enum {
  AURONEX_OK = 0,
  AURONEX_ERR_INVALID_ARG = 1,
  AURONEX_ERR_HOST_KEY_UNKNOWN = 2,
  AURONEX_ERR_HOST_KEY_CHANGED = 3,
  AURONEX_ERR_AUTH_FAILED = 4,
  AURONEX_ERR_CREDENTIAL_UNAVAILABLE = 5,
  AURONEX_ERR_IO = 6,
  AURONEX_ERR_LICENSE_REQUIRED = 7,
  AURONEX_ERR_UNSUPPORTED = 8
} AuronexStatus;

/* Callbacks supplied by the host application (no global state). */
typedef struct {
  /* Return 0 = trust new key, 1 = reject; fingerprint is SHA-256 base64. */
  int32_t (*on_host_key_unknown)(void *ctx, const char *address, uint16_t port,
                                 const char *algorithm, const char *fingerprint);
  /* Return 0 = accept changed key after explicit user confirmation, 1 = reject. */
  int32_t (*on_host_key_changed)(void *ctx, const char *address, uint16_t port,
                                 const char *stored_fingerprint, const char *presented_fingerprint);
  /* Interactive/MFA prompts: fill responses[i] buffers, return 0 or 1. */
  int32_t (*on_auth_prompt)(void *ctx, const char *name, size_t prompt_count,
                            const char **prompts, int *echoes, char **responses);
  /* Credential lookup: write secret into out_buf (NUL-terminated), return 0 if found. */
  int32_t (*on_credential_load)(void *ctx, const char *reference, char *out_buf, size_t out_len);
  /* Output chunks (raw PTY bytes). */
  void (*on_output)(void *ctx, const uint8_t *bytes, size_t len);
} AuronexCallbacks;

AuronexStatus auronex_abi_version(void);
AuronexRuntime *auronex_runtime_new(const char *data_dir, const AuronexCallbacks *callbacks, void *ctx);
void auronex_runtime_free(AuronexRuntime *runtime);

/* Connect returns an opaque session handle; secrets are transient. */
AuronexStatus auronex_ssh_connect(AuronexRuntime *runtime, const char *host_id,
                                  const char *auth_method_json, uint32_t cols, uint32_t rows,
                                  AuronexSession **out_session);
AuronexStatus auronex_ssh_send_input(AuronexSession *session, const uint8_t *data, size_t len);
AuronexStatus auronex_ssh_resize(AuronexSession *session, uint32_t cols, uint32_t rows);
AuronexStatus auronex_ssh_disconnect(AuronexSession *session);
void auronex_session_free(AuronexSession *session);

/* SFTP browse / transfer queue (v1 skeleton). */
AuronexStatus auronex_sftp_connect(AuronexRuntime *runtime, const char *host_id,
                                   const char *password, AuronexSftpManager **out_sftp);
void auronex_sftp_free(AuronexSftpManager *sftp);

#ifdef __cplusplus
}
#endif
#endif /* AURONEX_CORE_V1_H */
