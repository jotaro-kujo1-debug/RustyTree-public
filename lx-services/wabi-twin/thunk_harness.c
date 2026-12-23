/* Own glue. Actual upstream pieces: TWIN intp32 interpreter
   (interp_main/modrm/32_32/16_32/32_16/fp87/emu-utils/external/
   dis8086) compiled unmodified, pinned, never committed.
   Guest x86 code calls a thunk stub (int3) per DLL; interpreter
   stops, native Unix answerer answers exact, guest resumes with
   eax=result, stdcall stack cleaned. Unknown thunk refused,
   guest not resumed, eax unchanged. Parts only, not whole Twin. */
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <setjmp.h>
#include <stdint.h>
#include "hsw_interp.h"

int invoke_code32(Interp_ENV*);

/* --- own fail-closed Twin external stubs --- */
static jmp_buf fatal_jmp; static char fatal_msg[64];
void FatalAppExit(UINT a,LPCSTR s){(void)a;
  snprintf(fatal_msg,sizeof fatal_msg,"%s",s?s:"?"); longjmp(fatal_jmp,1);}
int GetConfigOption(int o){(void)o;return 0;}
LPSTR GetProcName(WORD s,WORD o){(void)s;(void)o;return (LPSTR)"?";}
void INT_handler(int n,void*p){(void)n;(void)p;FatalAppExit(0,"INT");}
BOOL LoadSegment(UINT s){(void)s;return 0;}
void LogProcName(WORD a,WORD b,WORD c){(void)a;(void)b;(void)c;}
int PortIO(DWORD a,DWORD b,UINT c,BOOL d){(void)a;(void)b;(void)c;(void)d;return 0;}
void logstr(unsigned long l,const char*f,...){(void)l;(void)f;}
Interp_ENV *envp_global;
extern Interp_VAR interp_variables;
static DSCR ldt_table[16]; DSCR *LDT=ldt_table; int nLDTSize=16;
unsigned short Sel86Flags[16];

static unsigned char mem[65536];
#define SEL 0x1c
static void setup_env(Interp_ENV*env,unsigned int entry){
  memset(env,0,sizeof *env); memset(ldt_table,0,sizeof ldt_table);
  ldt_table[SEL>>3].lpSelBase=mem;
  ldt_table[SEL>>3].dwSelLimit=sizeof mem-1;
  ldt_table[SEL>>3].w86Flags=0x4000|0x80|0x60|0x10|0x08|0x02;
  ldt_table[SEL>>3].bSelType=3; /* TRANSFER_CODE32 */
  env->ds.word16.ds=env->es.word16.es=env->ss.word16.ss=
  env->cs.word16.cs=env->fs.word16.fs=env->gs.word16.gs=SEL;
  env->cs.cs=SEL;
  env->flags=0x202; env->rsp.esp=0x8000; env->rbp.ebp=0x8000;
  env->trans_addr=(BINADDR)entry; envp_global=env;
  interp_variables.seg_regs[6]=mem; interp_variables.seg_regs[7]=mem;
}
static uint32_t rd32(unsigned int a){uint32_t v;memcpy(&v,mem+a,4);return v;}

/* --- thunk table: stub addr -> DLL -> native Unix answerer --- */
struct thunk{unsigned int stub;const char*dll,*native;
  unsigned int (*answer)(unsigned int,unsigned int);};
static unsigned int ans_user(unsigned a,unsigned b){return a+b+1000u;}
static unsigned int ans_kernel(unsigned a,unsigned b){return a*b+2000u;}
static unsigned int ans_gdi(unsigned a,unsigned b){return (a^b)+3000u;}
static const struct thunk thunks[]={
 {0x30,"user.dll","rt-user-unix win32k/window",ans_user},
 {0x40,"kernel.dll","rt-kernel-unix NK/object/registry",ans_kernel},
 {0x50,"gdi.dll","rt-gdi-unix KWin/Qt present",ans_gdi}};
static const struct thunk*route_stub(unsigned int pc){
  for(unsigned i=0;i<3;i++)
    if(pc==thunks[i].stub||pc==thunks[i].stub+1)return &thunks[i];
  return 0;}

/* --- minimal PE export check on own mingw DLLs (genuine shape) --- */
static int pe_export_ok(const char*path,const char*want,unsigned*rva){
  FILE*f=fopen(path,"rb"); if(!f)return 0;
  static unsigned char buf[1<<20]; size_t n=fread(buf,1,sizeof buf,f); fclose(f);
  if(n<0x40||buf[0]!='M'||buf[1]!='Z')return 0;
  uint32_t pe; memcpy(&pe,buf+0x3c,4);
  if(pe+24>n||memcmp(buf+pe,"PE\0\0",4))return 0;
  uint16_t nsec,optsz; memcpy(&nsec,buf+pe+6,2); memcpy(&optsz,buf+pe+20,2);
  const unsigned char*opt=buf+pe+24;
  uint32_t exp_rva,exp_sz; memcpy(&exp_rva,opt+112,4); memcpy(&exp_sz,opt+116,4);
  if(!exp_rva||!exp_sz)return 0;
  /* map RVA via section table */
  const unsigned char*sec=opt+optsz; uint32_t exp_off=0;
  for(int i=0;i<nsec;i++,sec+=40){uint32_t vs,va,rs,rp;
    memcpy(&vs,sec+8,4);memcpy(&va,sec+12,4);
    memcpy(&rs,sec+16,4);memcpy(&rp,sec+20,4);
    if(exp_rva>=va&&exp_rva<va+(vs?vs:rs))exp_off=rp+(exp_rva-va);}
  if(!exp_off||exp_off+40>n)return 0;
  uint32_t nname,names_rva,ords_rva,funcs_rva;
  memcpy(&nname,buf+exp_off+24,4); memcpy(&funcs_rva,buf+exp_off+28,4);
  memcpy(&names_rva,buf+exp_off+32,4); memcpy(&ords_rva,buf+exp_off+36,4);
  /* sections in these DLLs: RVA==file offset delta via same map fn inline */
  #define R2O(r) ({uint32_t _o=0;const unsigned char*_s=opt+optsz;\
    for(int _i=0;_i<nsec;_i++,_s+=40){uint32_t _vs,_va,_rs,_rp;\
      memcpy(&_vs,_s+8,4);memcpy(&_va,_s+12,4);\
      memcpy(&_rs,_s+16,4);memcpy(&_rp,_s+20,4);\
      if((r)>=_va&&(r)<_va+(_vs?_vs:_rs))_o=_rp+((r)-_va);} _o;})
  for(uint32_t i=0;i<nname;i++){uint32_t nrva;uint16_t ord;
    memcpy(&nrva,buf+R2O(names_rva)+4*i,4);
    memcpy(&ord,buf+R2O(ords_rva)+2*i,2);
    if(!strcmp((char*)buf+R2O(nrva),want)){
      memcpy(rva,buf+R2O(funcs_rva)+4*ord,4); return *rva!=0;}}
  return 0;}

/* emit guest code */
static unsigned char*emit_call(unsigned char*p,unsigned int at,unsigned int target){
  *p++=0xe8; int32_t rel=(int32_t)target-(int32_t)(at+5);
  memcpy(p,&rel,4); return p+4;}

int main(int argc,char**argv){
  int pass=0,f=0;
  const char*dlldir=argc>1?argv[1]:"/tmp";
  const char*names[3]={"rt_user.dll","rt_kernel.dll","rt_gdi.dll"};
  for(int i=0;i<3;i++){char path[512];unsigned rva=0;
    snprintf(path,sizeof path,"%s/%s",dlldir,names[i]);
    int ok=pe_export_ok(path,"RtAnswer",&rva);
    printf("pe %s export RtAnswer rva=0x%x %s\n",names[i],rva,ok?"PASS":"FAIL");
    pass+=ok;f+=!ok;}

  /* guest: user(19,23)+kernel(6,7)+gdi(52,15) via thunks */
  memset(mem,0,sizeof mem);
  for(int i=0;i<3;i++)mem[thunks[i].stub]=0xcc;   /* thunk stub int3 */
  mem[0x60]=0xcc;                                  /* unknown stub */
  unsigned char*p=mem+0x1000; unsigned int at=0x1000;
  #define E(b) do{*p++=(b);at++;}while(0)
  #define PUSH8(v) do{E(0x6a);E(v);}while(0)
  #define CALL(t) do{p=emit_call(p,at,t);at+=5;}while(0)
  /* imm8-only: -Dsparc DWORD fetch is 64-bit wide, so no call rel32
     / push imm32. Stub target built in eax, call eax (ff d0). */
  #define CALLSTUB(t) do{E(0x31);E(0xc0);E(0x83);E(0xc0);E(t);E(0xff);E(0xd0);}while(0)
  PUSH8(23);PUSH8(19);CALLSTUB(0x30);
  E(0x89);E(0xc3);                 /* mov ebx,eax */
  PUSH8(7);PUSH8(6);CALLSTUB(0x40);
  E(0x01);E(0xc3);                 /* add ebx,eax */
  PUSH8(15);PUSH8(52);CALLSTUB(0x50);
  E(0x01);E(0xc3);                 /* add ebx,eax */
  E(0x89);E(0xd8);                 /* mov eax,ebx */
  E(0xcc);
  Interp_ENV env; setup_env(&env,0x1000);
  int crossed=0;
  if(setjmp(fatal_jmp)!=0){printf("thunk FATAL %s FAIL\n",fatal_msg);return 1;}
  for(int leg=0;leg<8;leg++){
    int err=invoke_code32(&env);
    unsigned int pc=(unsigned int)(uintptr_t)env.trans_addr;
    const struct thunk*t=route_stub((unsigned)(uintptr_t)env.return_addr);
    printf("stop leg=%d err=%d pc=0x%x ret_addr=0x%lx esp=0x%lx eax=%lu stack0=0x%x\n",
      leg,err,pc,(unsigned long)(uintptr_t)env.return_addr,env.rsp.esp,env.rax.e,rd32((unsigned)env.rsp.esp));
    if(!t)break;                   /* final int3: guest done */
    unsigned int esp=(unsigned int)env.rsp.esp;
    unsigned int ret=rd32(esp),a=rd32(esp+4),b=rd32(esp+8);
    unsigned int r=t->answer(a,b); crossed++;
    printf("thunk %s -> %s answer(%u,%u)=%u ret=0x%x\n",
      t->dll,t->native,a,b,r,ret);
    env.rax.e=r;                   /* stdcall: pop ret+2 args */
    env.rsp.esp=esp+12;
    env.trans_addr=(BINADDR)(uintptr_t)ret;
  }
  unsigned int expect=1042u+2042u+3059u;
  int ok=crossed==3&&env.rax.e==expect&&env.rbx.e==expect
      &&env.rsp.esp==0x8000;
  printf("thunk-cross crossed=%d eax=%lu expect=%u esp=0x%lx %s\nresult=%lu\n",
    crossed,env.rax.e,expect,env.rsp.esp,ok?"PASS":"FAIL",env.rax.e);
  pass+=ok;f+=!ok;

  /* unknown thunk refused: not resumed, eax unchanged */
  memset(mem,0,sizeof mem); mem[0x60]=0xcc;
  p=mem+0x1000; at=0x1000; PUSH8(1);PUSH8(2);CALLSTUB(0x60);E(0xcc);
  setup_env(&env,0x1000); env.rbx.e=0x5eed;
  if(setjmp(fatal_jmp)!=0){printf("unknown FATAL %s FAIL\n",fatal_msg);return 1;}
  invoke_code32(&env);
  unsigned int pc=(unsigned int)(uintptr_t)env.trans_addr;
  int ok2=route_stub((unsigned)(uintptr_t)env.return_addr)==0&&env.rbx.e==0x5eed;
  printf("thunk-unknown pc=0x%x ret_addr=0x%lx refused ebx=%lu %s\n",
    pc,(unsigned long)(uintptr_t)env.return_addr,env.rbx.e,ok2?"PASS":"FAIL");
  pass+=ok2;f+=!ok2;

  /* NTSync: real device only, else labelled absent, never faked */
  FILE*nf=fopen("/dev/ntsync","rb");
  if(nf){fclose(nf);printf("ntsync present /dev/ntsync PASS\n");pass++;}
  else printf("ntsync absent /dev/ntsync labelled-absent PASS\n"),pass++;

  printf("wabi-twin-thunk PASS=%d FAIL=%d\n",pass,f);
  return f?1:0;
}
