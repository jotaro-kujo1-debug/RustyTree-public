/* MS-PNRP v4 wire codec: SOLICIT/ADVERTISE/REQUEST/FLOOD + CPA/ROUTE_ENTRY.
 * Membrane, established=false. Spec: [MS-PNRP] 2.2.1 header, 2.2.2.1-4
 * messages, 2.2.3.1 Encoded CPA. Message ints network byte order,
 * FieldID/Length elements start on 4-byte boundaries; CPA internals
 * little-endian. No Microsoft code/binaries; written from open spec. */
#ifndef PNRP_WIRE_H
#define PNRP_WIRE_H
#include <stdint.h>
#include <stddef.h>
#define PNRP_PORT 3540
#define PNRP_MSG_SOLICIT 0x01
#define PNRP_MSG_ADVERTISE 0x02
#define PNRP_MSG_REQUEST 0x03
#define PNRP_MSG_FLOOD 0x04
#define PNRP_MSG_ACK 0x09
#define PNRP_MSG_LOOKUP 0x0B
#define PNRP_MSG_INQUIRE 0x07
#define PNRP_MSG_AUTHORITY 0x08
#define PNRP_ID_LEN 32
#define PNRP_NONCE_HASH_LEN 20
#define PNRP_NONCE_LEN 16
#define PNRP_MAX_ADDRS 4
#define PNRP_MAX_FLOODED 8
typedef struct { uint16_t port; uint8_t addr[16]; } pnrp_endpoint;
/* Encoded CPA (minimal unsecured shape: C flag, no friendly name;
 * public-key+signature carried as opaque trailing blob). */
typedef struct {
  uint8_t flags; /* X F C A U R bits: 20 10 08 04 02 01 */
  uint64_t not_after; /* FILETIME 100ns since 1601, LE on wire */
  uint8_t service_location[16];
  uint8_t nonce[PNRP_NONCE_LEN];
  uint8_t binary_authority[20]; int has_authority;
  uint8_t classifier_hash[20]; int has_classifier;
  pnrp_endpoint addrs[PNRP_MAX_ADDRS]; uint16_t num_addrs;
  const uint8_t* opaque; size_t opaque_len; /* pubkey+signature, decode view */
} pnrp_cpa;
typedef struct {
  uint8_t type; uint32_t message_id;
  uint32_t acked_id; int has_acked;
  uint8_t hashed_nonce[PNRP_NONCE_HASH_LEN]; int has_nonce;
  uint8_t nonce[PNRP_NONCE_LEN]; int has_plain_nonce;
  uint8_t ids[16][PNRP_ID_LEN]; uint16_t num_ids;
  int flood_d; int has_flood_controls;
  uint8_t validate_id[PNRP_ID_LEN]; int has_validate_id;
  uint8_t route_id[PNRP_ID_LEN]; pnrp_cpa route_cpa; int has_route;
  pnrp_endpoint flooded[PNRP_MAX_FLOODED]; uint16_t num_flooded;
  uint8_t target_id[PNRP_ID_LEN]; int has_target;
  uint16_t lookup_criteria; /* significant bits */
  uint32_t flags; int has_flags;
  uint32_t split_size, split_offset; int has_split;
  pnrp_cpa validate_cpa; int has_validate_cpa;
} pnrp_msg;
/* peer cache: route entries learned from FLOOD/AUTHORITY */
#define PNRP_CACHE_MAX 32
typedef struct { uint8_t id[PNRP_ID_LEN]; pnrp_cpa cpa; int used; } pnrp_cache_entry;
typedef struct { pnrp_cache_entry e[PNRP_CACHE_MAX]; } pnrp_cache;
int pnrp_cache_insert(pnrp_cache*c,const uint8_t*id,const pnrp_cpa*cpa);
const pnrp_cache_entry* pnrp_cache_find(const pnrp_cache*c,const uint8_t*id);
const pnrp_cache_entry* pnrp_cache_closest(const pnrp_cache*c,const uint8_t*target);
/* returns bytes written or -1 */
int pnrp_encode_solicit(uint8_t*buf,size_t cap,uint32_t msg_id,const uint8_t*hashed_nonce);
int pnrp_encode_advertise(uint8_t*buf,size_t cap,uint32_t msg_id,uint32_t acked_id,
  const uint8_t*hashed_nonce,const uint8_t*ids,uint16_t num_ids);
int pnrp_encode_request(uint8_t*buf,size_t cap,uint32_t msg_id,
  const uint8_t*nonce,const uint8_t*ids,uint16_t num_ids);
int pnrp_encode_flood(uint8_t*buf,size_t cap,uint32_t msg_id,int d_bit,
  const uint8_t*validate_id,const uint8_t*route_entry,size_t route_len,
  const pnrp_endpoint*flooded,uint16_t num_flooded);
/* CPA / ROUTE_ENTRY (route = 32B PNRP ID + Encoded CPA) */
int pnrp_encode_cpa(uint8_t*buf,size_t cap,const pnrp_cpa*cpa,
  const uint8_t*opaque,size_t opaque_len);
int pnrp_decode_cpa(const uint8_t*buf,size_t len,pnrp_cpa*out);
int pnrp_encode_route_entry(uint8_t*buf,size_t cap,const uint8_t*id,
  const pnrp_cpa*cpa,const uint8_t*opaque,size_t opaque_len);
int pnrp_decode_route_entry(const uint8_t*buf,size_t len,
  uint8_t id_out[PNRP_ID_LEN],pnrp_cpa*out);
int pnrp_encode_ack(uint8_t*buf,size_t cap,uint32_t msg_id,uint32_t acked_id);
int pnrp_encode_lookup(uint8_t*buf,size_t cap,uint32_t msg_id,
  uint16_t criteria_bits,const uint8_t*target_id,const uint8_t*validate_id,
  const pnrp_endpoint*path,uint16_t num_path);
int pnrp_encode_inquire(uint8_t*buf,size_t cap,uint32_t msg_id,uint32_t flags,
  const uint8_t*validate_id,const uint8_t*nonce);
int pnrp_encode_authority(uint8_t*buf,size_t cap,uint32_t msg_id,uint32_t acked_id,
  uint32_t flags,const uint8_t*route_entry,size_t route_len);
/* PNRP ID derivation [MS-PNRP] 3.1.4.4.1:
 * ClassifierHash=SHA1(classifier UTF-16LE, no NUL)
 * P2PID=first16(SHA1(ClassifierHash,BinaryAuthority,ClassifierHash,"PNRP"))
 * PNRP ID=(P2PID<<128)|ServiceLocation. Authority "0" or 40 hex digits. */
void pnrp_sha1(const uint8_t*data,size_t len,uint8_t out[20]);
int pnrp_classifier_hash(const char*classifier_utf8,uint8_t out[20]);
int pnrp_parse_authority(const char*authority,uint8_t out[20]);
int pnrp_derive_id(const char*authority,const char*classifier,
  const uint8_t service_location[16],uint8_t id_out[PNRP_ID_LEN]);
int pnrp_id_from_cpa(const pnrp_cpa*cpa,uint8_t id_out[PNRP_ID_LEN]);
/* 0 ok, -1 malformed */
int pnrp_decode(const uint8_t*buf,size_t len,pnrp_msg*out);
#endif
