/* MS-PNRP v4 wire codec: SOLICIT / ADVERTISE encode+decode.
 * Membrane, established=false. Spec: [MS-PNRP] 2.2.1 header,
 * 2.2.2.1 SOLICIT, 2.2.2.2 ADVERTISE. All ints network byte order,
 * FieldID/Length elements start on 4-byte boundaries.
 * No Microsoft code/binaries; written from open spec. */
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
#define PNRP_ID_LEN 32
#define PNRP_NONCE_HASH_LEN 20
typedef struct {
  uint8_t type; uint32_t message_id;
  uint32_t acked_id; int has_acked;
  uint8_t hashed_nonce[PNRP_NONCE_HASH_LEN]; int has_nonce;
  uint8_t ids[16][PNRP_ID_LEN]; uint16_t num_ids;
} pnrp_msg;
/* returns bytes written or -1 */
int pnrp_encode_solicit(uint8_t*buf,size_t cap,uint32_t msg_id,const uint8_t*hashed_nonce);
int pnrp_encode_advertise(uint8_t*buf,size_t cap,uint32_t msg_id,uint32_t acked_id,
  const uint8_t*hashed_nonce,const uint8_t*ids,uint16_t num_ids);
/* 0 ok, -1 malformed */
int pnrp_decode(const uint8_t*buf,size_t len,pnrp_msg*out);
#endif
