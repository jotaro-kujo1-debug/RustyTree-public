/* libp2p.so — Linux shim boundary for Windows p2p.dll peer surface.
 * Membrane: in-process registry + IPv6 UDP socket, loopback register/resolve.
 * No cloud join, no grouping/HomeGroup yet, established=false.
 * Real p2p.dll from user-provided Windows ISO on a Windows seat; never committed. */
#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include <stdlib.h>
#include <unistd.h>
#include <arpa/inet.h>
#include <sys/socket.h>
#include "pnrp_wire.h"
#define S_OK 0
#define E_FAIL ((int)0x80004005)
#define PEER_E_NOT_INITIALIZED ((int)0x80632091)
#define PEER_E_INVALID_PARAMETER ((int)0x806320A1)
static int started=0, sock=-1;
static pnrp_cache cache;
static uint32_t next_msg=1;
/* PEER_PNRP_ENDPOINT_INFO first field is pwzPeerName (wide). */
static int wide_to_ascii(const uint16_t*w,char*out,size_t cap){
  if(!w)return -1; size_t i=0;
  while(w[i]){ if(i+1>=cap||w[i]>0x7F)return -1; out[i]=(char)w[i]; i++; }
  out[i]=0; return i?0:-1;
}
static int split_name(char*name,char**authority,char**classifier){
  char*dot=strchr(name,'.'); if(!dot||dot==name||!dot[1])return -1;
  *dot=0; *authority=name; *classifier=dot+1; return 0;
}
int PeerPnrpStartup(uint16_t ver){
  fprintf(stderr,"[p2p-shim] PeerPnrpStartup ver=0x%04x\n",ver);
  memset(&cache,0,sizeof cache);
  sock=socket(AF_INET6,SOCK_DGRAM,0);
  if(sock>=0){ struct sockaddr_in6 a={0}; a.sin6_family=AF_INET6;
    inet_pton(AF_INET6,"::1",&a.sin6_addr);
    if(bind(sock,(struct sockaddr*)&a,sizeof a)!=0){close(sock);sock=-1;} }
  fprintf(stderr,"[p2p-shim] udp socket=%d loopback-only established=false\n",sock);
  started=1; return S_OK;
}
int PeerPnrpShutdown(void){ fprintf(stderr,"[p2p-shim] PeerPnrpShutdown\n");
  if(sock>=0)close(sock); sock=-1; started=0; return S_OK; }
int PeerPnrpRegister(void* info, void** h){
  if(!started)return PEER_E_NOT_INITIALIZED;
  if(!info||!h)return PEER_E_INVALID_PARAMETER;
  char name[256], *authority, *classifier;
  if(wide_to_ascii(*(uint16_t**)info,name,sizeof name)!=0||
     split_name(name,&authority,&classifier)!=0)return PEER_E_INVALID_PARAMETER;
  uint8_t loc[16]={0}; loc[15]=1;
  uint8_t id[32];
  if(pnrp_derive_id(authority,classifier,loc,id)!=0)return PEER_E_INVALID_PARAMETER;
  pnrp_cpa cpa; memset(&cpa,0,sizeof cpa); cpa.flags=0x08;
  pnrp_classifier_hash(classifier,cpa.classifier_hash);
  for(int i=0;i<16;i++)cpa.service_location[i]=loc[15-i];
  cpa.num_addrs=1; cpa.addrs[0].port=PNRP_PORT; cpa.addrs[0].addr[15]=1;
  if(pnrp_cache_insert(&cache,id,&cpa)!=0)return E_FAIL;
  uint8_t route[256], flood[512];
  int rl=pnrp_encode_route_entry(route,sizeof route,id,&cpa,0,0);
  int fl=rl>0?pnrp_encode_flood(flood,sizeof flood,next_msg++,1,id,route,rl,0,0):-1;
  ssize_t sent=-1;
  if(sock>=0&&fl>0){ struct sockaddr_in6 a={0}; a.sin6_family=AF_INET6;
    a.sin6_port=htons(PNRP_PORT); inet_pton(AF_INET6,"::1",&a.sin6_addr);
    sent=sendto(sock,flood,fl,0,(struct sockaddr*)&a,sizeof a); }
  fprintf(stderr,"[p2p-shim] register %s.%s route=%d flood=%d udp_sent=%zd established=false\n",
    authority,classifier,rl,fl,sent);
  *h=(void*)0x1; return S_OK;
}
typedef struct{uint16_t port;uint8_t addr[16];} shim_endpoint;
static shim_endpoint resolved[1];
int PeerPnrpResolve(void* name_w, void* cloud, uint32_t* count, void** eps){
  (void)cloud;
  if(!started)return PEER_E_NOT_INITIALIZED;
  if(!name_w||!count||!eps)return PEER_E_INVALID_PARAMETER;
  char name[256], *authority, *classifier;
  if(wide_to_ascii((uint16_t*)name_w,name,sizeof name)!=0||
     split_name(name,&authority,&classifier)!=0)return PEER_E_INVALID_PARAMETER;
  uint8_t loc[16]={0}, target[32];
  if(pnrp_derive_id(authority,classifier,loc,target)!=0)return PEER_E_INVALID_PARAMETER;
  *count=0; *eps=0;
  for(int i=0;i<PNRP_CACHE_MAX;i++){
    if(cache.e[i].used&&!memcmp(cache.e[i].id,target,16)&&cache.e[i].cpa.num_addrs){
      resolved[0].port=cache.e[i].cpa.addrs[0].port;
      memcpy(resolved[0].addr,cache.e[i].cpa.addrs[0].addr,16);
      *count=1; *eps=resolved;
      fprintf(stderr,"[p2p-shim] resolve %s.%s -> port=%u loopback established=false\n",
        authority,classifier,resolved[0].port);
      return S_OK;
    }
  }
  fprintf(stderr,"[p2p-shim] resolve %s.%s not-found\n",authority,classifier);
  return E_FAIL;
}
int PeerGroupCreate(void* props, void** h){
  fprintf(stderr,"[p2p-shim] PeerGroupCreate props=%p\n",props);
  if(!props||!h)return PEER_E_INVALID_PARAMETER; *h=(void*)0x2; return S_OK; }
int PeerGroupConnect(void* h){
  fprintf(stderr,"[p2p-shim] PeerGroupConnect h=%p (grouping not implemented)\n",h);
  return PEER_E_NOT_INITIALIZED; }
int PeerGroupClose(void* h){
  fprintf(stderr,"[p2p-shim] PeerGroupClose h=%p\n",h); return S_OK; }
