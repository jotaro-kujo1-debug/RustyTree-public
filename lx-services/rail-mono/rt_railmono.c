/* RustyTree rail-mono membrane: own code.
 * RAIL window-order subset per [MS-RDPERP] 2.2.1.3.1 (see README for sources).
 * Records only: no real RAIL session, no real window is created or claimed.
 * Linux file visibility + association opener proof in same run. */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <dirent.h>
#include <unistd.h>
#include <sys/wait.h>
#include <limits.h>

/* TS_WINDOW_ORDER_HEADER: Header(1) OrderSize(2 LE) FieldsPresentFlags(4 LE) WindowId(4 LE) = 11 */
#define HDR_BYTE 0x2e /* altsec header, orderType TS_ALTSEC_WINDOW 0x0B; spec example byte */
#define F_TYPE   0x01000000u
#define F_NEW    0x10000000u
#define F_DELETED 0x20000000u
#define F_OWNER  0x00000002u
#define F_STYLE  0x00000008u
#define F_SHOW   0x00000010u
#define F_TITLE  0x00000004u
#define F_WNDOFFSET 0x00000800u
#define F_WNDSIZE   0x00000400u
#define F_KNOWN (F_TYPE|F_NEW|F_DELETED|F_OWNER|F_STYLE|F_SHOW|F_TITLE|F_WNDOFFSET|F_WNDSIZE)

static void put16(uint8_t*p,uint16_t v){p[0]=v;p[1]=v>>8;}
static void put32(uint8_t*p,uint32_t v){p[0]=v;p[1]=v>>8;p[2]=v>>16;p[3]=v>>24;}
static uint16_t get16(const uint8_t*p){return p[0]|(p[1]<<8);}
static uint32_t get32(const uint8_t*p){return p[0]|(p[1]<<8)|(p[2]<<16)|((uint32_t)p[3]<<24);}

typedef struct{uint32_t guest_id,local_id,style,ext;int32_t x,y;uint32_t w,h;uint8_t show;int alive;char title[64];} Rec;
static Rec recs[16]; static int nrec; static uint32_t next_local=0xA5000001u;
static int created,updated,destroyed,refused,unknown;
static int pass,fail;
#define CHECK(c) do{if(c){pass++;}else{fail++;printf("FAIL line=%d %s\n",__LINE__,#c);}}while(0)

static Rec* find(uint32_t id){for(int i=0;i<nrec;i++)if(recs[i].alive&&recs[i].guest_id==id)return &recs[i];return NULL;}

/* guest-side encode: fields in spec packet order owner,style,ext,show,title,wndoffset,wndsize
 * (absent-flag fields between title and wndoffset are skipped, per spec) */
static size_t encode(uint8_t*buf,uint32_t flags,uint32_t id,uint32_t owner,uint32_t style,uint32_t ext,
                     uint8_t show,const char*title,int32_t x,int32_t y,uint32_t w,uint32_t h){
  uint8_t*p=buf+11;
  if(flags&F_OWNER){put32(p,owner);p+=4;}
  if(flags&F_STYLE){put32(p,style);put32(p+4,ext);p+=8;}
  if(flags&F_SHOW){*p++=show;}
  if(flags&F_TITLE){size_t n=strlen(title);put16(p,(uint16_t)(n*2));p+=2;
    for(size_t i=0;i<n;i++){put16(p,(uint16_t)title[i]);p+=2;}}
  if(flags&F_WNDOFFSET){put32(p,(uint32_t)x);put32(p+4,(uint32_t)y);p+=8;}
  if(flags&F_WNDSIZE){put32(p,w);put32(p+4,h);p+=8;}
  size_t total=p-buf; buf[0]=HDR_BYTE; put16(buf+1,(uint16_t)total); put32(buf+3,flags); put32(buf+7,id);
  return total;
}

/* Linux-side decode+apply. Returns 0 ok, -1 refused fail-closed. */
static int apply(const uint8_t*buf,size_t len){
  if(len<11||buf[0]!=HDR_BYTE){refused++;return -1;}
  if(get16(buf+1)!=len){refused++;return -1;}
  uint32_t flags=get32(buf+3), id=get32(buf+7);
  if(!(flags&F_TYPE)){refused++;return -1;}
  if(flags&~F_KNOWN){unknown++;refused++;return -1;}
  const uint8_t*p=buf+11,*end=buf+len;
  uint32_t owner=0,style=0,ext=0,w=0,h=0; int32_t x=0,y=0; uint8_t show=0; char title[64]={0};
#define NEED(n) do{if(end-p<(n)){refused++;return -1;}}while(0)
  if(flags&F_OWNER){NEED(4);owner=get32(p);p+=4;(void)owner;}
  if(flags&F_STYLE){NEED(8);style=get32(p);ext=get32(p+4);p+=8;}
  if(flags&F_SHOW){NEED(1);show=*p++; if(show!=0&&show!=2&&show!=3&&show!=5){refused++;return -1;}}
  if(flags&F_TITLE){NEED(2);uint16_t cb=get16(p);p+=2; if(cb>520||cb%2){refused++;return -1;}
    NEED(cb); size_t n=cb/2; if(n>=sizeof title)n=sizeof title-1;
    for(size_t i=0;i<n;i++){uint16_t c=get16(p+i*2); title[i]=(c<128)?(char)c:'?';} p+=cb;}
  if(flags&F_WNDOFFSET){NEED(8);x=(int32_t)get32(p);y=(int32_t)get32(p+4);p+=8;}
  if(flags&F_WNDSIZE){NEED(8);w=get32(p);h=get32(p+4);p+=8;}
  if(p!=end){refused++;return -1;}
#undef NEED
  if(flags&F_DELETED){
    Rec*r=find(id); if(!r){refused++;return -1;}
    r->alive=0; destroyed++;
    printf("destroy guest=0x%x local=0x%x\n",id,r->local_id); return 0;
  }
  Rec*r=find(id);
  if(flags&F_NEW){
    if(r||nrec>=16){refused++;return -1;}
    r=&recs[nrec++]; memset(r,0,sizeof*r); r->guest_id=id; r->local_id=next_local++; r->alive=1; created++;
  }else{
    if(!r){refused++;return -1;}
    updated++;
  }
  if(flags&F_STYLE){r->style=style;r->ext=ext;}
  if(flags&F_SHOW)r->show=show;
  if(flags&F_TITLE)snprintf(r->title,sizeof r->title,"%s",title);
  if(flags&F_WNDOFFSET){r->x=x;r->y=y;}
  if(flags&F_WNDSIZE){r->w=w;r->h=h;}
  printf("%s guest=0x%x local=0x%x title=%s show=%u x=%d y=%d w=%u h=%u\n",
    (flags&F_NEW)?"create":"update",id,r->local_id,r->title,r->show,r->x,r->y,r->w,r->h);
  return 0;
}

/* --- Linux file visibility + association opener --- */
static int spawned,open_refused;
static const char* opener_for(const char*name){
  const char*dot=strrchr(name,'.'); if(!dot)return NULL;
  if(!strcmp(dot,".txt"))return "/bin/cat";
  if(!strcmp(dot,".md"))return "/bin/cat";
  return NULL;
}
/* open profile-relative file; refuse escape/unknown ext, spawn nothing then */
static int open_profile_file(const char*root,const char*rel,char*out,size_t outcap){
  if(strstr(rel,"..")||rel[0]=='/'){open_refused++;printf("open_refused escape rel=%s\n",rel);return -1;}
  const char*op=opener_for(rel);
  if(!op){open_refused++;printf("open_refused unknown_ext rel=%s\n",rel);return -1;}
  char path[PATH_MAX]; snprintf(path,sizeof path,"%s/%s",root,rel);
  int pipefd[2]; if(pipe(pipefd))return -1;
  pid_t pid=fork();
  if(pid==0){dup2(pipefd[1],1);close(pipefd[0]);close(pipefd[1]);
    execl(op,op,path,(char*)NULL); _exit(127);}
  close(pipefd[1]); spawned++;
  ssize_t n=read(pipefd[0],out,outcap-1); close(pipefd[0]);
  int st; waitpid(pid,&st,0);
  if(n<0||!WIFEXITED(st)||WEXITSTATUS(st)!=0)return -1;
  out[n]=0;
  printf("opened rel=%s opener=%s argv_path=%s content=%s",rel,op,path,out);
  if(n==0||out[n-1]!='\n')printf("\n");
  return 0;
}

int main(void){
  uint8_t buf[1024]; size_t n;
  const uint32_t ID=0x00030024u;
  n=encode(buf,F_TYPE|F_NEW|F_OWNER|F_STYLE|F_SHOW|F_TITLE|F_WNDOFFSET|F_WNDSIZE,ID,
           0,0x14cf0000u,0x00000100u,5,"Notepad",100,50,800,600);
  CHECK(apply(buf,n)==0);
  Rec*r=find(ID); CHECK(r&&r->local_id==0xA5000001u&&r->x==100&&r->y==50&&r->w==800&&r->h==600&&r->show==5&&!strcmp(r->title,"Notepad"));
  /* move+resize update, existing window */
  n=encode(buf,F_TYPE|F_WNDOFFSET|F_WNDSIZE,ID,0,0,0,0,NULL,200,80,1024,768);
  CHECK(apply(buf,n)==0); CHECK(r->x==200&&r->y==80&&r->w==1024&&r->h==768&&r->show==5);
  /* show-state update: minimized */
  n=encode(buf,F_TYPE|F_SHOW,ID,0,0,0,2,NULL,0,0,0,0);
  CHECK(apply(buf,n)==0); CHECK(r->show==2);
  /* unknown flag bit outside verified subset: fail closed, record unchanged */
  n=encode(buf,F_TYPE|0x04000000u,ID,0,0,0,0,NULL,0,0,0,0);
  CHECK(apply(buf,n)!=0); CHECK(r->x==200&&r->show==2);
  /* truncated order: fail closed */
  n=encode(buf,F_TYPE|F_WNDOFFSET,ID,0,0,0,0,NULL,999,999,0,0);
  CHECK(apply(buf,n-4)!=0); CHECK(r->x==200);
  /* second window, then destroy first, update-after-destroy refused */
  n=encode(buf,F_TYPE|F_NEW|F_SHOW|F_TITLE|F_WNDOFFSET|F_WNDSIZE,0x00030025u,0,0,0,5,"Calc",10,10,320,240);
  CHECK(apply(buf,n)==0);
  n=encode(buf,F_TYPE|F_DELETED,ID,0,0,0,0,NULL,0,0,0,0);
  CHECK(apply(buf,n)==0); CHECK(find(ID)==NULL&&find(0x00030025u)!=NULL);
  n=encode(buf,F_TYPE|F_SHOW,ID,0,0,0,5,NULL,0,0,0,0);
  CHECK(apply(buf,n)!=0);
  printf("rail counters created=%d updated=%d destroyed=%d refused=%d unknown=%d alive=%d\n",
         created,updated,destroyed,refused,unknown,find(0x00030025u)?1:0);
  CHECK(created==2&&updated==2&&destroyed==1&&refused==3&&unknown==1);

  /* profile-shaped tree with a real Linux file */
  char root[]="/tmp/rt-railmono-XXXXXX"; CHECK(mkdtemp(root)!=NULL);
  char doc[512]; CHECK(snprintf(doc,sizeof doc,"%s/Documents",root)<(int)sizeof doc);
  char cmd[560]; CHECK(snprintf(cmd,sizeof cmd,"mkdir -p %s",doc)<(int)sizeof cmd); CHECK(system(cmd)==0);
  char f[560]; CHECK(snprintf(f,sizeof f,"%s/note.txt",doc)<(int)sizeof f);
  FILE*fp=fopen(f,"w"); CHECK(fp!=NULL); fputs("linux-file-visible\n",fp); fclose(fp);
  snprintf(f,sizeof f,"%s/blob.xyz",doc); fp=fopen(f,"w"); fputs("nope\n",fp); fclose(fp);
  /* discovery listing, same flat shape shell Documents discovery uses */
  DIR*d=opendir(doc); CHECK(d!=NULL); int listed=0; struct dirent*e;
  while((e=readdir(d))){ if(e->d_name[0]=='.')continue; listed++; printf("listed Documents/%s\n",e->d_name); }
  closedir(d); CHECK(listed==2);
  char out[256]={0};
  CHECK(open_profile_file(root,"Documents/note.txt",out,sizeof out)==0);
  CHECK(!strcmp(out,"linux-file-visible\n"));
  CHECK(open_profile_file(root,"Documents/blob.xyz",out,sizeof out)!=0);
  CHECK(open_profile_file(root,"../etc/passwd",out,sizeof out)!=0);
  printf("file counters spawned=%d open_refused=%d\n",spawned,open_refused);
  CHECK(spawned==1&&open_refused==2);
  printf("test_railmono PASS=%d FAIL=%d\n",pass,fail);
  return fail?1:0;
}
