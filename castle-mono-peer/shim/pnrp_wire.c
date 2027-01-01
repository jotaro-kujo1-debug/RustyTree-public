#include "pnrp_wire.h"
#include <string.h>
static void put16(uint8_t*p,uint16_t v){p[0]=v>>8;p[1]=v;}
static void put32(uint8_t*p,uint32_t v){p[0]=v>>24;p[1]=v>>16;p[2]=v>>8;p[3]=v;}
static uint16_t get16(const uint8_t*p){return (p[0]<<8)|p[1];}
static uint32_t get32(const uint8_t*p){return ((uint32_t)p[0]<<24)|((uint32_t)p[1]<<16)|((uint32_t)p[2]<<8)|p[3];}
static int header(uint8_t*buf,size_t cap,uint8_t type,uint32_t id){
  if(cap<12)return -1;
  put16(buf,0x0010); put16(buf+2,0x000C); /* PNRP_HEADER, len 12 */
  buf[4]=0x51; buf[5]=0x04; buf[6]=0x00; buf[7]=type; /* id, v4.0, type */
  put32(buf+8,id); return 12;
}
static int nonce_field(uint8_t*buf,size_t cap,const uint8_t*n){
  if(cap<24)return -1;
  put16(buf,0x0092); put16(buf+2,0x0018); memcpy(buf+4,n,20); return 24;
}
int pnrp_encode_solicit(uint8_t*buf,size_t cap,uint32_t id,const uint8_t*n){
  int o=header(buf,cap,PNRP_MSG_SOLICIT,id); if(o<0)return -1;
  int r=nonce_field(buf+o,cap-o,n); if(r<0)return -1; return o+r;
}
int pnrp_encode_advertise(uint8_t*buf,size_t cap,uint32_t id,uint32_t acked,
  const uint8_t*n,const uint8_t*ids,uint16_t num){
  if(num>16)return -1;
  int o=header(buf,cap,PNRP_MSG_ADVERTISE,id); if(o<0)return -1;
  if(cap-o<8)return -1;
  put16(buf+o,0x0018); put16(buf+o+2,0x0008); put32(buf+o+4,acked); o+=8;
  int arr=12+num*32; if((int)(cap-o)<arr)return -1;
  put16(buf+o,0x0060); put16(buf+o+2,(uint16_t)arr);
  put16(buf+o+4,num); put16(buf+o+6,(uint16_t)(8+num*32));
  put16(buf+o+8,0x0030); put16(buf+o+10,0x0020);
  if(num)memcpy(buf+o+12,ids,num*32);
  o+=arr;
  int r=nonce_field(buf+o,cap-o,n); if(r<0)return -1; return o+r;
}
int pnrp_decode(const uint8_t*buf,size_t len,pnrp_msg*out){
  memset(out,0,sizeof(*out));
  if(len<12)return -1;
  if(get16(buf)!=0x0010||get16(buf+2)!=0x000C)return -1;
  if(buf[4]!=0x51||buf[5]!=0x04)return -1;
  out->type=buf[7]; out->message_id=get32(buf+8);
  size_t o=12;
  while(o+4<=len){
    uint16_t fid=get16(buf+o), flen=get16(buf+o+2);
    if(flen<4||o+flen>len)return -1;
    if(fid==0x0018&&flen>=8){out->acked_id=get32(buf+o+4);out->has_acked=1;}
    else if(fid==0x0092&&flen>=24){memcpy(out->hashed_nonce,buf+o+4,20);out->has_nonce=1;}
    else if(fid==0x0060&&flen>=12){
      uint16_t num=get16(buf+o+4), elen=get16(buf+o+10);
      if(elen!=32||num>16||12+(size_t)num*32>flen)return -1;
      out->num_ids=num; memcpy(out->ids,buf+o+12,num*32);
    }
    o+=flen; while(o%4&&o<len)o++; /* 4-byte boundary padding */
  }
  return o<=len?0:-1;
}
