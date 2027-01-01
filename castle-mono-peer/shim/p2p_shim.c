/* libp2p.so — Linux shim boundary for Windows p2p.dll peer surface.
 * Membrane only: logs calls, tracks startup state, returns honest errors.
 * Wire engine (MS-PNRP IPv6 UDP 3540, MS-HGRP/MS-PPGRH grouping) NOT here yet.
 * Real p2p.dll comes from user-provided Windows ISO on a Windows seat;
 * never committed, never redistributed. */
#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include "pnrp_wire.h"
#define S_OK 0
#define PEER_E_NOT_INITIALIZED ((int)0x80632091)
#define PEER_E_INVALID_PARAMETER ((int)0x806320A1)
static int started = 0;
int PeerPnrpStartup(uint16_t ver){ fprintf(stderr,"[p2p-shim] PeerPnrpStartup ver=0x%04x\n",ver); started=1; return S_OK; }
int PeerPnrpShutdown(void){ fprintf(stderr,"[p2p-shim] PeerPnrpShutdown\n"); started=0; return S_OK; }
int PeerPnrpRegister(void* info, void** h){ fprintf(stderr,"[p2p-shim] PeerPnrpRegister info=%p\n",info);
  if(!started) return PEER_E_NOT_INITIALIZED; if(!info||!h) return PEER_E_INVALID_PARAMETER;
  /* wire membrane: build CPA+ROUTE_ENTRY+FLOOD bytes, no socket yet */
  pnrp_cpa cpa; memset(&cpa,0,sizeof cpa); cpa.flags=0x08;
  cpa.num_addrs=1; cpa.addrs[0].port=PNRP_PORT; cpa.addrs[0].addr[15]=1;
  uint8_t id[32]={0}, route[256], flood[512];
  int rl=pnrp_encode_route_entry(route,sizeof route,id,&cpa,0,0);
  int fl=rl>0?pnrp_encode_flood(flood,sizeof flood,1,1,id,route,rl,0,0):-1;
  fprintf(stderr,"[p2p-shim] register wire route=%d flood=%d established=false\n",rl,fl);
  *h=(void*)0x1; return S_OK; }
int PeerPnrpResolve(void* name, void* cloud, uint32_t* count, void** eps){
  fprintf(stderr,"[p2p-shim] PeerPnrpResolve name=%p cloud=%p\n",name,cloud);
  if(!started) return PEER_E_NOT_INITIALIZED; if(count)*count=0; if(eps)*eps=0; return PEER_E_NOT_INITIALIZED; }
int PeerGroupCreate(void* props, void** h){ fprintf(stderr,"[p2p-shim] PeerGroupCreate props=%p\n",props);
  if(!props||!h) return PEER_E_INVALID_PARAMETER; *h=(void*)0x2; return S_OK; }
int PeerGroupConnect(void* h){ fprintf(stderr,"[p2p-shim] PeerGroupConnect h=%p (no wire engine)\n",h);
  return PEER_E_NOT_INITIALIZED; }
int PeerGroupClose(void* h){ fprintf(stderr,"[p2p-shim] PeerGroupClose h=%p\n",h); return S_OK; }
