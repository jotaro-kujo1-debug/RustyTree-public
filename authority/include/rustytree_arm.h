/* RustyTree arm interface for Wine 10.16 ntdll unix side.
 *
 * Wine executes. When a Wine ntdll path returns
 * STATUS_NOT_IMPLEMENTED (0xC0000002) — and only then — the arm
 * calls the Rust authority (token/session/registry) and returns
 * its NTSTATUS. Half-working FIXME paths stay in Wine untouched.
 *
 * Link: librustytree_authority (authority crate, cdylib/staticlib
 * build is the next slice; symbols below are the contract).
 */
#ifndef RUSTYTREE_ARM_H
#define RUSTYTREE_ARM_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* 1 iff wine_status == STATUS_NOT_IMPLEMENTED. */
int32_t rustytree_arm_wakes(uint32_t wine_status);

/* Token identity arm. Writes required TOKEN_USER length, session,
 * and integrity RID through the out pointers (any may be NULL).
 * Returns NTSTATUS: Wine's status passthrough when the arm does
 * not wake, STATUS_BUFFER_TOO_SMALL with *out_required set when
 * buffer_len is short, STATUS_ACCESS_DENIED for session 0. */
uint32_t rustytree_arm_token_identity(uint32_t wine_status,
                                      uint32_t session,
                                      uint32_t integrity_rid,
                                      uint32_t buffer_len,
                                      uint32_t *out_required,
                                      uint32_t *out_session,
                                      uint32_t *out_integrity);

#ifdef __cplusplus
}
#endif

#endif /* RUSTYTREE_ARM_H */
