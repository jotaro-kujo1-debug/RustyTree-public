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
    else if(fid==0x0038&&flen>=36){memcpy(out->target_id,buf+o+4,32);out->has_target=1;}
    else if(fid==0x0045&&flen>=12){out->lookup_criteria=get16(buf+o+4);}
    else if(fid==0x0093&&flen>=20){memcpy(out->nonce,buf+o+4,16);out->has_plain_nonce=1;}
    else if(fid==0x0043&&flen>=7){out->flood_d=buf[o+5]&1;out->has_flood_controls=1;}
    else if(fid==0x0039&&flen>=36){memcpy(out->validate_id,buf+o+4,32);out->has_validate_id=1;}
    else if(fid==0x009A&&flen>4){
      if(pnrp_decode_route_entry(buf+o+4,flen-4,out->route_id,&out->route_cpa)!=0)return -1;
      out->has_route=1;
    }
    else if(fid==0x0040&&flen>=8){out->flags=get32(buf+o+4);out->has_flags=1;}
    else if(fid==0x0098&&flen>=12){out->split_size=get32(buf+o+4);
      out->split_offset=get32(buf+o+8);out->has_split=1;}
    else if(fid==0x009B&&flen>4){
      if(pnrp_decode_cpa(buf+o+4,flen-4,&out->validate_cpa)!=0)return -1;
      out->has_validate_cpa=1;}
    else if(fid==0x009E&&flen>=12){
      uint16_t num=get16(buf+o+4), elen=get16(buf+o+10);
      if(elen!=18||num>PNRP_MAX_FLOODED||12+(size_t)num*18>flen)return -1;
      out->num_flooded=num;
      for(int i=0;i<num;i++){out->flooded[i].port=get16(buf+o+12+i*18);
        memcpy(out->flooded[i].addr,buf+o+14+i*18,16);}
    }
    o+=flen; while(o%4&&o<len)o++; /* 4-byte boundary padding */
  }
  return o<=len?0:-1;
}
/* --- REQUEST / FLOOD / CPA / ROUTE_ENTRY (2027-01-01 continuation) --- */
static void put16le(uint8_t*p,uint16_t v){p[0]=v;p[1]=v>>8;}
static uint16_t get16le(const uint8_t*p){return p[0]|(p[1]<<8);}
static void put64le(uint8_t*p,uint64_t v){for(int i=0;i<8;i++)p[i]=v>>(8*i);}
static uint64_t get64le(const uint8_t*p){uint64_t v=0;for(int i=7;i>=0;i--)v=(v<<8)|p[i];return v;}
static int id_array(uint8_t*buf,size_t cap,const uint8_t*ids,uint16_t num){
  if(num>16)return -1; int arr=12+num*32; if((int)cap<arr)return -1;
  put16(buf,0x0060); put16(buf+2,(uint16_t)arr);
  put16(buf+4,num); put16(buf+6,(uint16_t)(8+num*32));
  put16(buf+8,0x0030); put16(buf+10,0x0020);
  if(num)memcpy(buf+12,ids,num*32); return arr;
}
int pnrp_encode_request(uint8_t*buf,size_t cap,uint32_t id,
  const uint8_t*nonce,const uint8_t*ids,uint16_t num){
  int o=header(buf,cap,PNRP_MSG_REQUEST,id); if(o<0)return -1;
  if(cap-o<20)return -1;
  put16(buf+o,0x0093); put16(buf+o+2,0x0014); memcpy(buf+o+4,nonce,16); o+=20;
  int r=id_array(buf+o,cap-o,ids,num); if(r<0)return -1; return o+r;
}
int pnrp_encode_cpa(uint8_t*buf,size_t cap,const pnrp_cpa*c,
  const uint8_t*opaque,size_t opaque_len){
  if(c->num_addrs>PNRP_MAX_ADDRS)return -1;
  size_t need=48+((c->flags&0x04)?20:0)+((c->flags&0x08)?20:0)
    +4+(size_t)c->num_addrs*18+4+opaque_len;
  if(cap<need||need>0xFFFF)return -1;
  memset(buf,0,need);
  put16le(buf,(uint16_t)need); buf[2]=0; buf[3]=2; /* cpa v2.0 */
  buf[4]=0; buf[5]=4; /* pnrp v4.0 */
  buf[6]=c->flags; buf[7]=0;
  put64le(buf+8,c->not_after);
  memcpy(buf+16,c->service_location,16);
  memcpy(buf+32,c->nonce,16);
  size_t o=48;
  if(c->flags&0x04){memcpy(buf+o,c->binary_authority,20);o+=20;}
  if(c->flags&0x08){memcpy(buf+o,c->classifier_hash,20);o+=20;}
  put16le(buf+o,c->num_addrs); put16le(buf+o+2,18); o+=4;
  for(int i=0;i<c->num_addrs;i++){
    put16le(buf+o,c->addrs[i].port); memcpy(buf+o+2,c->addrs[i].addr,16); o+=18;
  }
  put16le(buf+o,0); put16le(buf+o+2,4); o+=4; /* NumPayloads, TotalBytes */
  if(opaque_len)memcpy(buf+o,opaque,opaque_len);
  return (int)need;
}
int pnrp_decode_cpa(const uint8_t*buf,size_t len,pnrp_cpa*out){
  memset(out,0,sizeof(*out));
  if(len<48+4+4)return -1;
  uint16_t total=get16le(buf);
  if(total!=len||buf[3]!=2||buf[5]!=4)return -1;
  out->flags=buf[6];
  if(!(out->flags&0x0C))return -1; /* A or C must be set */
  out->not_after=get64le(buf+8);
  memcpy(out->service_location,buf+16,16);
  memcpy(out->nonce,buf+32,16);
  size_t o=48;
  if(out->flags&0x04){ if(o+20>len)return -1;
    memcpy(out->binary_authority,buf+o,20); out->has_authority=1; o+=20; }
  if(out->flags&0x08){ if(o+20>len)return -1;
    memcpy(out->classifier_hash,buf+o,20); out->has_classifier=1; o+=20; }
  if(out->flags&0x10){ if(o+2>len)return -1; /* FriendlyNameLen+name */
    uint16_t fl=get16le(buf+o); if(fl<1||fl>78||o+2+fl>len)return -1; o+=2+fl; }
  if(o+4>len)return -1;
  uint16_t na=get16le(buf+o), alen=get16le(buf+o+2); o+=4;
  if(na>PNRP_MAX_ADDRS||alen!=18||o+(size_t)na*18+4>len)return -1;
  if(!(out->flags&0x01)&&na==0)return -1; /* non-revoke needs address */
  out->num_addrs=na;
  for(int i=0;i<na;i++){ out->addrs[i].port=get16le(buf+o);
    memcpy(out->addrs[i].addr,buf+o+2,16); o+=18; }
  uint16_t np=get16le(buf+o), tb=get16le(buf+o+2);
  if(np>1||tb<4||tb>210||o+tb>len)return -1;
  o+=tb;
  out->opaque=buf+o; out->opaque_len=len-o;
  return 0;
}
int pnrp_encode_route_entry(uint8_t*buf,size_t cap,const uint8_t*id,
  const pnrp_cpa*cpa,const uint8_t*opaque,size_t opaque_len){
  if(cap<32)return -1; memcpy(buf,id,32);
  int r=pnrp_encode_cpa(buf+32,cap-32,cpa,opaque,opaque_len);
  return r<0?-1:32+r;
}
int pnrp_decode_route_entry(const uint8_t*buf,size_t len,
  uint8_t id_out[PNRP_ID_LEN],pnrp_cpa*out){
  if(len<32)return -1; memcpy(id_out,buf,32);
  return pnrp_decode_cpa(buf+32,len-32,out);
}
int pnrp_encode_flood(uint8_t*buf,size_t cap,uint32_t id,int d_bit,
  const uint8_t*validate_id,const uint8_t*route,size_t route_len,
  const pnrp_endpoint*flooded,uint16_t num_flooded){
  if(num_flooded>PNRP_MAX_FLOODED)return -1;
  int o=header(buf,cap,PNRP_MSG_FLOOD,id); if(o<0)return -1;
  if(cap-o<8)return -1; /* FLOOD_CONTROLS len7 + 1 pad */
  put16(buf+o,0x0043); put16(buf+o+2,0x0007);
  buf[o+4]=0; buf[o+5]=d_bit?1:0; buf[o+6]=0; buf[o+7]=0; o+=8;
  if(cap-o<36)return -1; /* VALIDATE_PNRP_ID */
  put16(buf+o,0x0039); put16(buf+o+2,0x0024);
  memcpy(buf+o+4,validate_id,32); o+=36;
  if(route){
    if(cap-o<4+(int)route_len)return -1;
    put16(buf+o,0x009A); put16(buf+o+2,(uint16_t)(4+route_len));
    memcpy(buf+o+4,route,route_len); o+=4+(int)route_len;
    while(o%4){ if((size_t)o>=cap)return -1; buf[o++]=0; }
  }
  int arr=12+num_flooded*18; if((int)(cap-o)<arr)return -1;
  put16(buf+o,0x009E); put16(buf+o+2,(uint16_t)arr);
  put16(buf+o+4,num_flooded); put16(buf+o+6,(uint16_t)(8+num_flooded*18));
  put16(buf+o+8,0x009D); put16(buf+o+10,18);
  for(int i=0;i<num_flooded;i++){
    put16(buf+o+12+i*18,flooded[i].port);
    memcpy(buf+o+14+i*18,flooded[i].addr,16);
  }
  return o+arr;
}

int pnrp_encode_ack(uint8_t*buf,size_t cap,uint32_t id,uint32_t acked){
  int o=header(buf,cap,PNRP_MSG_ACK,id); if(o<0)return -1;
  if(cap-o<8)return -1;
  put16(buf+o,0x0018); put16(buf+o+2,0x0008); put32(buf+o+4,acked);
  return o+8;
}
int pnrp_encode_lookup(uint8_t*buf,size_t cap,uint32_t id,
  uint16_t criteria,const uint8_t*target,const uint8_t*validate,
  const pnrp_endpoint*path,uint16_t num_path){
  if(num_path>PNRP_MAX_FLOODED)return -1;
  int o=header(buf,cap,PNRP_MSG_LOOKUP,id); if(o<0)return -1;
  if(cap-o<12+36+36)return -1;
  put16(buf+o,0x0045); put16(buf+o+2,0x000C); /* LOOKUP_CONTROLS */
  put16(buf+o+4,criteria); buf[o+6]=0; buf[o+7]=0;
  put32(buf+o+8,0); o+=12;
  put16(buf+o,0x0038); put16(buf+o+2,0x0024);
  memcpy(buf+o+4,target,32); o+=36;
  put16(buf+o,0x0039); put16(buf+o+2,0x0024);
  memcpy(buf+o+4,validate,32); o+=36;
  int arr=12+num_path*18; if((int)(cap-o)<arr)return -1;
  put16(buf+o,0x009E); put16(buf+o+2,(uint16_t)arr);
  put16(buf+o+4,num_path); put16(buf+o+6,(uint16_t)(8+num_path*18));
  put16(buf+o+8,0x009D); put16(buf+o+10,18);
  for(int i=0;i<num_path;i++){ put16(buf+o+12+i*18,path[i].port);
    memcpy(buf+o+14+i*18,path[i].addr,16); }
  return o+arr;
}
int pnrp_cache_insert(pnrp_cache*c,const uint8_t*id,const pnrp_cpa*cpa){
  for(int i=0;i<PNRP_CACHE_MAX;i++) if(c->e[i].used&&!memcmp(c->e[i].id,id,32)){
    c->e[i].cpa=*cpa; return 0; }
  for(int i=0;i<PNRP_CACHE_MAX;i++) if(!c->e[i].used){
    memcpy(c->e[i].id,id,32); c->e[i].cpa=*cpa; c->e[i].used=1; return 0; }
  return -1;
}
const pnrp_cache_entry* pnrp_cache_find(const pnrp_cache*c,const uint8_t*id){
  for(int i=0;i<PNRP_CACHE_MAX;i++)
    if(c->e[i].used&&!memcmp(c->e[i].id,id,32)) return &c->e[i];
  return 0;
}
const pnrp_cache_entry* pnrp_cache_closest(const pnrp_cache*c,const uint8_t*target){
  const pnrp_cache_entry*best=0;
  for(int i=0;i<PNRP_CACHE_MAX;i++){ if(!c->e[i].used)continue;
    if(!best){best=&c->e[i];continue;}
    /* numeric distance on 256-bit ids, bytewise from MSB */
    for(int b=0;b<32;b++){
      int d1=c->e[i].id[b]-target[b]; if(d1<0)d1=-d1;
      int d2=best->id[b]-target[b]; if(d2<0)d2=-d2;
      if(d1!=d2){ if(d1<d2)best=&c->e[i]; break; }
    }
  }
  return best;
}

/* --- SHA-1 (RFC3174, public-domain style implementation) + ID derivation --- */
typedef struct{uint32_t h[5];uint64_t len;uint8_t buf[64];size_t n;} sha1_ctx;
static uint32_t rol32(uint32_t v,int b){return (v<<b)|(v>>(32-b));}
static void sha1_block(sha1_ctx*c,const uint8_t*p){
  uint32_t w[80]; for(int i=0;i<16;i++)w[i]=get32(p+i*4);
  for(int i=16;i<80;i++)w[i]=rol32(w[i-3]^w[i-8]^w[i-14]^w[i-16],1);
  uint32_t a=c->h[0],b=c->h[1],d=c->h[2],e=c->h[3],f=c->h[4];
  for(int i=0;i<80;i++){uint32_t k,t;
    if(i<20){t=(b&d)|((~b)&e);k=0x5A827999;}
    else if(i<40){t=b^d^e;k=0x6ED9EBA1;}
    else if(i<60){t=(b&d)|(b&e)|(d&e);k=0x8F1BBCDC;}
    else{t=b^d^e;k=0xCA62C1D6;}
    uint32_t tmp=rol32(a,5)+t+f+k+w[i]; f=e;e=d;d=rol32(b,30);b=a;a=tmp;}
  c->h[0]+=a;c->h[1]+=b;c->h[2]+=d;c->h[3]+=e;c->h[4]+=f;
}
static void sha1_init(sha1_ctx*c){c->h[0]=0x67452301;c->h[1]=0xEFCDAB89;
  c->h[2]=0x98BADCFE;c->h[3]=0x10325476;c->h[4]=0xC3D2E1F0;c->len=0;c->n=0;}
static void sha1_update(sha1_ctx*c,const uint8_t*p,size_t len){
  c->len+=len;
  while(len){size_t take=64-c->n; if(take>len)take=len;
    memcpy(c->buf+c->n,p,take);c->n+=take;p+=take;len-=take;
    if(c->n==64){sha1_block(c,c->buf);c->n=0;}}
}
static void sha1_final(sha1_ctx*c,uint8_t out[20]){
  uint64_t bits=c->len*8; uint8_t pad=0x80; sha1_update(c,&pad,1);
  pad=0; while(c->n!=56)sha1_update(c,&pad,1);
  uint8_t lb[8]; for(int i=0;i<8;i++)lb[i]=bits>>(56-8*i);
  /* feed length without counting: manual block tail */
  memcpy(c->buf+56,lb,8); sha1_block(c,c->buf);
  for(int i=0;i<5;i++)put32(out+i*4,c->h[i]);
}
void pnrp_sha1(const uint8_t*data,size_t len,uint8_t out[20]){
  sha1_ctx c;sha1_init(&c);sha1_update(&c,data,len);sha1_final(&c,out);
}
int pnrp_classifier_hash(const char*classifier,uint8_t out[20]){
  if(!classifier||!*classifier)return -1;
  sha1_ctx c;sha1_init(&c);
  for(const uint8_t*p=(const uint8_t*)classifier;*p;){
    uint32_t cp; int n;
    if(*p<0x80){cp=*p;n=1;}
    else if((*p&0xE0)==0xC0&&(p[1]&0xC0)==0x80){cp=((*p&0x1F)<<6)|(p[1]&0x3F);n=2;}
    else if((*p&0xF0)==0xE0&&(p[1]&0xC0)==0x80&&(p[2]&0xC0)==0x80){
      cp=((*p&0x0F)<<12)|((p[1]&0x3F)<<6)|(p[2]&0x3F);n=3;}
    else if((*p&0xF8)==0xF0&&(p[1]&0xC0)==0x80&&(p[2]&0xC0)==0x80&&(p[3]&0xC0)==0x80){
      cp=((*p&7)<<18)|((p[1]&0x3F)<<12)|((p[2]&0x3F)<<6)|(p[3]&0x3F);n=4;}
    else return -1;
    p+=n;
    if(cp>0xFFFF){cp-=0x10000;uint16_t hi=0xD800+(cp>>10),lo=0xDC00+(cp&0x3FF);
      uint8_t b[4]={hi,hi>>8,lo,lo>>8};sha1_update(&c,b,4);}
    else{uint8_t b[2]={cp,cp>>8};sha1_update(&c,b,2);}
  }
  sha1_final(&c,out);return 0;
}
static int hexv(char ch){if(ch>='0'&&ch<='9')return ch-'0';
  if(ch>='a'&&ch<='f')return ch-'a'+10;
  if(ch>='A'&&ch<='F')return ch-'A'+10;return -1;}
int pnrp_parse_authority(const char*authority,uint8_t out[20]){
  if(!authority)return -1; memset(out,0,20);
  if(!strcmp(authority,"0"))return 0;
  if(strlen(authority)!=40)return -1;
  for(int i=0;i<20;i++){int hi=hexv(authority[2*i]),lo=hexv(authority[2*i+1]);
    if(hi<0||lo<0)return -1; out[i]=(hi<<4)|lo;}
  return 0;
}
static void id_from_hashes(const uint8_t chash[20],const uint8_t authority[20],
  const uint8_t service_location[16],uint8_t id_out[32]){
  sha1_ctx c;sha1_init(&c);
  sha1_update(&c,chash,20);sha1_update(&c,authority,20);
  sha1_update(&c,chash,20);sha1_update(&c,(const uint8_t*)"PNRP",4);
  uint8_t digest[20];sha1_final(&c,digest);
  memcpy(id_out,digest,16);memcpy(id_out+16,service_location,16);
}
int pnrp_derive_id(const char*authority,const char*classifier,
  const uint8_t service_location[16],uint8_t id_out[32]){
  uint8_t auth[20],chash[20];
  if(pnrp_parse_authority(authority,auth)!=0)return -1;
  if(pnrp_classifier_hash(classifier,chash)!=0)return -1;
  id_from_hashes(chash,auth,service_location,id_out);return 0;
}
int pnrp_id_from_cpa(const pnrp_cpa*cpa,uint8_t id_out[32]){
  if(!cpa->has_classifier)return -1;
  uint8_t auth[20]={0},loc[16];
  if(cpa->has_authority)for(int i=0;i<20;i++)auth[i]=cpa->binary_authority[19-i];
  for(int i=0;i<16;i++)loc[i]=cpa->service_location[15-i];
  id_from_hashes(cpa->classifier_hash,auth,loc,id_out);return 0;
}
/* --- INQUIRE / AUTHORITY --- */
int pnrp_encode_inquire(uint8_t*buf,size_t cap,uint32_t id,uint32_t flags,
  const uint8_t*validate_id,const uint8_t*nonce){
  int o=header(buf,cap,PNRP_MSG_INQUIRE,id);if(o<0)return -1;
  if(cap-o<8+36+20)return -1;
  put16(buf+o,0x0040);put16(buf+o+2,0x0008);put32(buf+o+4,flags);o+=8;
  put16(buf+o,0x0039);put16(buf+o+2,0x0024);
  memcpy(buf+o+4,validate_id,32);o+=36;
  put16(buf+o,0x0093);put16(buf+o+2,0x0014);
  memcpy(buf+o+4,nonce,16);o+=20;
  return o;
}
int pnrp_encode_authority(uint8_t*buf,size_t cap,uint32_t id,uint32_t acked,
  uint32_t flags,const uint8_t*route,size_t route_len){
  int o=header(buf,cap,PNRP_MSG_AUTHORITY,id);if(o<0)return -1;
  if(cap-o<8+8)return -1;
  put16(buf+o,0x0018);put16(buf+o+2,0x0008);put32(buf+o+4,acked);o+=8;
  put16(buf+o,0x0040);put16(buf+o+2,0x0008);put32(buf+o+4,flags);o+=8;
  if(route){
    if(cap-o<4+(int)route_len)return -1;
    put16(buf+o,0x009A);put16(buf+o+2,(uint16_t)(4+route_len));
    memcpy(buf+o+4,route,route_len);o+=4+(int)route_len;
    while(o%4){if((size_t)o>=cap)return -1;buf[o++]=0;}
  }
  return o;
}
