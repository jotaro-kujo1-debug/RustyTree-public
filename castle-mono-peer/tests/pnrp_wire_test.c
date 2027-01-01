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
#define CHECK(c,m) do{printf("%s %s\n",(c)?"ok":"FAIL",m); if(!(c))fails++;}while(0)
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
  printf("port=%d RESULT %s established=false\n",port,fails?"FAIL":"wire-ok");
  close(srv); close(cli);
  return fails?1:0;
}
