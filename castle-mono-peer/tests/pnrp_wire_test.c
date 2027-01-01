/* PNRP wire roundtrip + UDP 3540 loopback SOLICIT->ADVERTISE simulation.
 * Membrane: loopback only, no XP/Windows seat, established=false. */
#include "../shim/pnrp_wire.h"
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <arpa/inet.h>
#include <sys/socket.h>
#include <errno.h>
#include <stdlib.h>
static int fails=0;
#define CHECK(c,m) do{int _c=(c); printf("%s %s\n",_c?"ok":"FAIL",m); if(!_c)fails++;}while(0)
int main(void){
  uint8_t nonce[20]; for(int i=0;i<20;i++)nonce[i]=0xA0+i;
  uint8_t ids[64]; for(int i=0;i<64;i++)ids[i]=i;
  uint8_t buf[512]; pnrp_msg m;
  int n=pnrp_encode_solicit(buf,sizeof buf,0x11223344,nonce);
  CHECK(n==36,"solicit len 36 (12 header + 24 hashed-nonce)");
  CHECK(buf[0]==0&&buf[1]==0x10&&buf[4]==0x51&&buf[5]==4&&buf[7]==1,"solicit header bytes");
  CHECK(pnrp_decode(buf,n,&m)==0&&m.type==1&&m.message_id==0x11223344
    &&m.has_nonce&&!memcmp(m.hashed_nonce,nonce,20),"solicit roundtrip");
  n=pnrp_encode_advertise(buf,sizeof buf,0x55667788,0x11223344,nonce,ids,2);
  CHECK(n==12+8+12+64+24,"advertise len");
  CHECK(pnrp_decode(buf,n,&m)==0&&m.type==2&&m.has_acked&&m.acked_id==0x11223344
    &&m.num_ids==2&&!memcmp(m.ids[1],ids+32,32)
    &&!memcmp(m.hashed_nonce,nonce,20),"advertise roundtrip");
  CHECK(pnrp_decode(buf,8,&m)!=0,"truncated rejected");
  /* REQUEST: NONCE 0x0093/20 + ID array */
  uint8_t plain[16]; for(int i=0;i<16;i++)plain[i]=0x50+i;
  n=pnrp_encode_request(buf,sizeof buf,0x99,plain,ids,2);
  CHECK(n==12+20+12+64,"request len");
  CHECK(pnrp_decode(buf,n,&m)==0&&m.type==3&&m.has_plain_nonce
    &&!memcmp(m.nonce,plain,16)&&m.num_ids==2
    &&!memcmp(m.ids[0],ids,32),"request roundtrip");
  /* CPA + ROUTE_ENTRY */
  pnrp_cpa cpa={0}; cpa.flags=0x08; cpa.not_after=0x01DB000000000000ULL;
  for(int i=0;i<16;i++){cpa.service_location[i]=i;cpa.nonce[i]=plain[i];}
  for(int i=0;i<20;i++)cpa.classifier_hash[i]=0xC0+i;
  cpa.num_addrs=1; cpa.addrs[0].port=3540;
  cpa.addrs[0].addr[15]=1; /* ::1 */
  uint8_t opaque[8]={1,2,3,4,5,6,7,8};
  uint8_t route[256];
  int rl=pnrp_encode_route_entry(route,sizeof route,ids,&cpa,opaque,8);
  CHECK(rl==32+48+20+4+18+4+8,"route entry len");
  uint8_t rid[32]; pnrp_cpa dc;
  CHECK(pnrp_decode_route_entry(route,rl,rid,&dc)==0&&!memcmp(rid,ids,32)
    &&dc.flags==0x08&&dc.has_classifier&&dc.num_addrs==1
    &&dc.addrs[0].port==3540&&dc.addrs[0].addr[15]==1
    &&dc.not_after==cpa.not_after&&dc.opaque_len==8
    &&!memcmp(dc.opaque,opaque,8),"cpa+route roundtrip");
  route[32]=0xFF; /* corrupt CPA length */
  CHECK(pnrp_decode_route_entry(route,rl,rid,&dc)!=0,"bad cpa length rejected");
  rl=pnrp_encode_route_entry(route,sizeof route,ids,&cpa,opaque,8);
  /* FLOOD: controls D + validate id + route + flooded list */
  pnrp_endpoint flooded_ep[1]={{3540,{0}}}; flooded_ep[0].addr[15]=1;
  n=pnrp_encode_flood(buf,sizeof buf,0x77,1,ids,route,rl,flooded_ep,1);
  CHECK(n>0,"flood encode");
  CHECK(pnrp_decode(buf,n,&m)==0&&m.type==4&&m.has_flood_controls&&m.flood_d==1
    &&m.has_validate_id&&!memcmp(m.validate_id,ids,32)
    &&m.has_route&&!memcmp(m.route_id,ids,32)
    &&m.route_cpa.num_addrs==1&&m.route_cpa.addrs[0].port==3540
    &&m.num_flooded==1&&m.flooded[0].port==3540
    &&m.flooded[0].addr[15]==1,"flood roundtrip route+cpa+flooded");
  buf[22]=0xFF; /* corrupt validate field length */
  CHECK(pnrp_decode(buf,n,&m)!=0,"corrupt flood rejected");
  /* SHA-1 known vector + PNRP ID derivation */
  uint8_t digest[20];
  pnrp_sha1((const uint8_t*)"abc",3,digest);
  static const uint8_t abc_sha1[20]={0xa9,0x99,0x3e,0x36,0x47,0x06,0x81,0x6a,
    0xba,0x3e,0x25,0x71,0x78,0x50,0xc2,0x6c,0x9c,0xd0,0xd8,0x9d};
  CHECK(!memcmp(digest,abc_sha1,20),"sha1 abc vector");
  uint8_t loc[16]={0}; loc[15]=1;
  uint8_t id1[32],id2[32],id3[32];
  CHECK(pnrp_derive_id("0","CastleTest",loc,id1)==0,"derive unsecured id");
  CHECK(pnrp_derive_id("0","CastleTest",loc,id2)==0&&!memcmp(id1,id2,32),
    "derive deterministic");
  CHECK(pnrp_derive_id("0","Other",loc,id3)==0&&memcmp(id1,id3,16),
    "classifier changes p2p id");
  CHECK(!memcmp(id1+16,loc,16),"service location low half");
  CHECK(pnrp_derive_id("zz","CastleTest",loc,id3)!=0,"bad authority rejected");
  CHECK(pnrp_derive_id("0123456789abcdef0123456789abcdef01234567",
    "CastleTest",loc,id3)==0&&memcmp(id1,id3,16),"secure authority changes id");
  /* CPA -> ID reconstruction matches derivation */
  pnrp_cpa cpa2={0}; cpa2.flags=0x08; cpa2.has_classifier=1;
  pnrp_classifier_hash("CastleTest",cpa2.classifier_hash);
  for(int i=0;i<16;i++)cpa2.service_location[i]=loc[15-i];
  cpa2.num_addrs=1; cpa2.addrs[0].port=3540; cpa2.addrs[0].addr[15]=1;
  uint8_t idc[32];
  CHECK(pnrp_id_from_cpa(&cpa2,idc)==0&&!memcmp(idc,id1,32),
    "cpa id reconstruction");
  /* INQUIRE / AUTHORITY codec */
  n=pnrp_encode_inquire(buf,sizeof buf,0xC1,1,id1,plain);
  CHECK(n==12+8+36+20&&pnrp_decode(buf,n,&m)==0&&m.type==7&&m.has_flags
    &&m.flags==1&&m.has_validate_id&&!memcmp(m.validate_id,id1,32)
    &&m.has_plain_nonce&&!memcmp(m.nonce,plain,16),"inquire roundtrip");
  rl=pnrp_encode_route_entry(route,sizeof route,id1,&cpa2,0,0);
  n=pnrp_encode_authority(buf,sizeof buf,0xC2,0xC1,0,route,rl);
  CHECK(pnrp_decode(buf,n,&m)==0&&m.type==8&&m.has_acked&&m.acked_id==0xC1
    &&m.has_route&&!memcmp(m.route_id,id1,32)
    &&m.route_cpa.num_addrs==1,"authority roundtrip route");
  rl=pnrp_encode_route_entry(route,sizeof route,ids,&cpa,opaque,8);
  /* UDP loopback on PNRP port 3540, IPv6 ::1 (link-local simulation) */
  int srv=socket(AF_INET6,SOCK_DGRAM,0), cli=socket(AF_INET6,SOCK_DGRAM,0);
  CHECK(srv>=0&&cli>=0,"ipv6 udp sockets");
  struct sockaddr_in6 a={0}; a.sin6_family=AF_INET6; a.sin6_port=htons(PNRP_PORT);
  inet_pton(AF_INET6,"::1",&a.sin6_addr);
  int port=PNRP_PORT;
  if(bind(srv,(struct sockaddr*)&a,sizeof a)!=0){ /* fallback if 3540 taken */
    a.sin6_port=htons(13540); port=13540;
    CHECK(bind(srv,(struct sockaddr*)&a,sizeof a)==0,"bind fallback 13540");
  } else printf("ok bind ::1:3540\n");
  struct timeval tv={2,0};
  setsockopt(cli,SOL_SOCKET,SO_RCVTIMEO,&tv,sizeof tv);
  setsockopt(srv,SOL_SOCKET,SO_RCVTIMEO,&tv,sizeof tv);
  n=pnrp_encode_solicit(buf,sizeof buf,0x11223344,nonce);
  ssize_t sent=sendto(cli,buf,n,0,(struct sockaddr*)&a,sizeof a);
  if(sent!=n&&(errno==EPERM||errno==EACCES)&&getenv("PNRP_ALLOW_BLOCKED")){
    printf("BLOCKED udp send errno=%d %s (container sandbox; Actions must pass)\n",errno,strerror(errno));
    printf("port=%d RESULT wire-ok udp-blocked established=false\n",port);
    return fails?1:0;
  }
  CHECK(sent==n,"send SOLICIT udp");
  uint8_t rb[512]; struct sockaddr_in6 from; socklen_t fl=sizeof from;
  int rn=recvfrom(srv,rb,sizeof rb,0,(struct sockaddr*)&from,&fl);
  CHECK(rn==36&&pnrp_decode(rb,rn,&m)==0&&m.type==1,"recv+decode SOLICIT");
  n=pnrp_encode_advertise(buf,sizeof buf,0x55667788,m.message_id,m.hashed_nonce,ids,2);
  CHECK(sendto(srv,buf,n,0,(struct sockaddr*)&from,fl)==n,"send ADVERTISE udp");
  rn=recvfrom(cli,rb,sizeof rb,0,NULL,NULL);
  CHECK(rn>0&&pnrp_decode(rb,rn,&m)==0&&m.type==2&&m.acked_id==0x11223344
    &&m.num_ids==2,"recv+decode ADVERTISE acked+ids");
  /* full cache-sync conversation: REQUEST -> ACK -> FLOOD -> cache */
  n=pnrp_encode_request(buf,sizeof buf,0xA1,plain,ids,1);
  CHECK(sendto(cli,buf,n,0,(struct sockaddr*)&a,sizeof a)==n,"send REQUEST udp");
  rn=recvfrom(srv,rb,sizeof rb,0,(struct sockaddr*)&from,&fl);
  CHECK(rn>0&&pnrp_decode(rb,rn,&m)==0&&m.type==3&&m.num_ids==1,"recv REQUEST");
  n=pnrp_encode_ack(buf,sizeof buf,0xA2,m.message_id);
  CHECK(sendto(srv,buf,n,0,(struct sockaddr*)&from,fl)==n,"send ACK udp");
  rn=recvfrom(cli,rb,sizeof rb,0,NULL,NULL);
  int ack_rc=rn>0?pnrp_decode(rb,rn,&m):-9;
  printf("debug ack rn=%d rc=%d type=%d acked=%x errno=%d\n",rn,ack_rc,m.type,m.acked_id,errno);
  CHECK(rn>0&&ack_rc==0&&m.type==9&&m.acked_id==0xA1,"recv ACK");
  n=pnrp_encode_flood(buf,sizeof buf,0xA3,0,ids,route,rl,flooded_ep,1);
  CHECK(sendto(srv,buf,n,0,(struct sockaddr*)&from,fl)==n,"send FLOOD udp");
  rn=recvfrom(cli,rb,sizeof rb,0,NULL,NULL);
  pnrp_cache cache={0};
  int flood_rc=rn>0?pnrp_decode(rb,rn,&m):-9;
  printf("debug flood rn=%d rc=%d type=%d has_route=%d errno=%d\n",rn,flood_rc,m.type,m.has_route,errno);
  int flood_ok=rn>0&&flood_rc==0&&m.type==4&&m.has_route;
  CHECK(flood_ok,"recv FLOOD route");
  if(flood_ok) pnrp_cache_insert(&cache,m.route_id,&m.route_cpa);
  const pnrp_cache_entry*hit=pnrp_cache_find(&cache,ids);
  CHECK(hit&&hit->cpa.num_addrs==1&&hit->cpa.addrs[0].port==3540,
    "cache insert+find from FLOOD");
  CHECK(pnrp_cache_closest(&cache,ids)==hit,"cache closest");
  n=pnrp_encode_ack(buf,sizeof buf,0xA2,0xA1);
  CHECK(n==20&&pnrp_decode(buf,n,&m)==0&&m.type==9&&m.acked_id==0xA1,"ack codec roundtrip");
  /* ACK + LOOKUP codec */
  n=pnrp_encode_lookup(buf,sizeof buf,0xB1,128,ids,ids,flooded_ep,1);
  CHECK(pnrp_decode(buf,n,&m)==0&&m.type==0x0B&&m.has_target
    &&m.lookup_criteria==128&&m.num_flooded==1,"lookup roundtrip");
  printf("port=%d RESULT %s established=false\n",port,fails?"FAIL":"wire-ok");
  close(srv); close(cli);
  return fails?1:0;
}
