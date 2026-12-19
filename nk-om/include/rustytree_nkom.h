/* RustyTree nk-om adapter C ABI for Wine ntdll (unix side).
   Allowlist: NtQueryObject basic/name; NtOpenDirectoryObject session dirs;
   NtCreateKey/NtOpenKey NKTest subtree (tree entries only).
   Wine server owns handle values; nk-object query.rs serializes bytes. */
#ifndef RUSTYTREE_NKOM_H
#define RUSTYTREE_NKOM_H
int rustytree_nkom_format_basic(unsigned int granted_access, unsigned int handle_count,
                                unsigned int pointer_count, unsigned int attributes,
                                unsigned int name_info_size, void *buffer,
                                unsigned int length, unsigned int *return_length);
int rustytree_nkom_format_name(const unsigned short *name, unsigned int name_bytes,
                               void *buffer, unsigned int length,
                               unsigned int *return_length);
int rustytree_nkom_format_directory_entries(const unsigned char *entries,
    unsigned int entries_len, unsigned int count, int status_in,
    unsigned int total_len, unsigned int single_entry, void *buffer,
    unsigned int size, unsigned int *used_count_out,
    unsigned int *ret_size_out);
int rustytree_nkom_validate_session_dir(const unsigned short *name,
                                        unsigned int name_bytes);
int rustytree_nkom_validate_registry_key(const unsigned short *name,
                                         unsigned int name_bytes);
int rustytree_nkom_format_integrity_label(unsigned int rid, void *buffer,
                                          unsigned int length,
                                          unsigned int *return_length);
int rustytree_nkom_parse_integrity_label(const unsigned char *sid,
                                         unsigned int sid_length,
                                         unsigned int attributes,
                                         unsigned int *rid_out);
int rustytree_nkom_copy_security_descriptor(const unsigned char *src,
    unsigned int src_length, unsigned char *dst, unsigned int dst_length,
    unsigned int *return_length);
int rustytree_nkom_sd_cache_copy(const unsigned char *src,
    unsigned int src_length, unsigned char *dst, unsigned int dst_length,
    unsigned int *return_length);
unsigned int rustytree_nkom_sd_cache_count(void);
int rustytree_nkom_access_check_policy(const unsigned char *sd,
    unsigned int sd_length, unsigned int desired_access,
    const unsigned char *token_sids, unsigned int token_sids_length,
    unsigned int integrity_rid, unsigned int *granted_out,
    unsigned int *decision_out);
/* Live access-check evaluator: wineserver validates token handle,
   builds snapshot blob v1 + NT SD, applies granted/status as final.
   audit_out 1 = audit ACE matched, no audit sink (honest). */
int rustytree_nkom_access_check_token(const unsigned char *sd,
    unsigned int sd_length, unsigned int desired_access,
    const unsigned int *mapping, unsigned int audit_requested,
    const unsigned char *snapshot, unsigned int snapshot_length,
    unsigned int integrity_rid, unsigned int *granted_out,
    int *access_status_out, unsigned int *audit_out,
    unsigned int *calls_out, unsigned int *priv_used_out);
unsigned int rustytree_nkom_access_check_calls(void);
/* Unicorn hybrid hand-off: allowlisted driver-slice IOCTL only. */
int rustytree_nkom_driver_slice_ioctl(unsigned int code,
    const unsigned char *in_buffer, unsigned int in_length,
    unsigned char *out_buffer, unsigned int out_length,
    unsigned int *return_length);
#endif
/* Token identity classes: wineserver supplies raw bytes + access
   decision; Rust validates/serializes TOKEN_* layouts. */
int rustytree_nkom_format_token_sid(const unsigned char *sid,
    unsigned int sid_length, unsigned int attributes,
    unsigned int with_attributes, void *buffer, unsigned int length,
    unsigned int *return_length);
int rustytree_nkom_format_token_groups(const unsigned int *attrs,
    unsigned int count, const unsigned char *sids,
    unsigned int sids_length, void *buffer, unsigned int length,
    unsigned int *return_length);
int rustytree_nkom_format_token_privileges(const unsigned char *privs,
    unsigned int count, void *buffer, unsigned int length,
    unsigned int *return_length);
int rustytree_nkom_format_token_default_dacl(const unsigned char *acl,
    unsigned int acl_length, void *buffer, unsigned int length,
    unsigned int *return_length);
