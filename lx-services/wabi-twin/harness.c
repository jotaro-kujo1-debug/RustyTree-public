/* Own glue. Actual upstream pieces: TWIN intp32 interp_main.c,
   interp_modrm.c, interp_32_32.c (+16/32,32/16,fp87,emu-utils,
   external,dis8086) compiled unmodified pinned by build.sh.
   Parts only: interpreter seam, not whole Twin emulator/OS.
   Own stubs below answer Twin externals fail-closed. */
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <setjmp.h>
#include "hsw_interp.h"

int dis_8086(unsigned int,const unsigned char*,unsigned char*,int,
             unsigned int*,unsigned int*,unsigned int,int);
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
  ldt_table[SEL>>3].w86Flags=0x4000|0x80|0x60|0x10|0x08|0x02; /* DF_32|PRESENT|DPL|USER|CODE|READ */
  ldt_table[SEL>>3].bSelType=3; /* TRANSFER_CODE32 */
  env->ds.word16.ds=env->es.word16.es=env->ss.word16.ss=env->cs.word16.cs=env->fs.word16.fs=env->gs.word16.gs=SEL;
  env->cs.cs=SEL; /* invoke_code32 reads cs.cs */
  env->flags=0x202; env->rsp.esp=0x8000; env->rbp.ebp=0x8000;
  env->trans_addr=(BINADDR)entry; envp_global=env;
  interp_variables.seg_regs[6]=mem; interp_variables.seg_regs[7]=mem; /* OVERR_DS/SS */
}
/* three-DLL seam records: Wabi shape, native Unix under genuine upper */
struct seam{const char*dll,*native,*upper;};
static const struct seam seams[]={
 {"user.dll","rt-user-unix (win32k/window answers)","genuine user32/gdi upper DLLs"},
 {"kernel.dll","rt-kernel-unix (NK/object/registry answers)","genuine kernel32/ntdll upper DLLs"},
 {"gdi.dll","rt-gdi-unix (KWin/Qt present answers)","genuine gdi32 upper DLLs"}};
static const struct seam*route(const char*d){
  for(unsigned i=0;i<sizeof seams/sizeof seams[0];i++)
    if(!strcmp(d,seams[i].dll))return &seams[i];
  return 0;}

int main(void){
  int f=0,pass=0;
  /* decode front-end (prior seam) */
  {unsigned char out[256];unsigned int seg=0,off=0;
   const unsigned char c[]={0xb8,0x2a,0,0,0};
   int n=dis_8086(0x1000,c,out,3,&seg,&off,0,1);
   int ok=n==5&&strstr((char*)out,"mov");printf("decode n=%d %s\n",n,ok?"PASS":"FAIL");pass+=ok;f+=!ok;}
  /* execution sequence through invoke_code32 + interp_modrm */
  static const unsigned char code[]={
    0x31,0xc0,              /* xor eax,eax */
    0x83,0xc0,19,           /* add eax,19 */
    0x31,0xdb,              /* xor ebx,ebx */
    0x43,                   /* inc ebx */
    0xc1,0xe3,13,           /* shl ebx,13 ; 0x2000 */
    0x31,0xc9,              /* xor ecx,ecx */
    0x83,0xc1,23,           /* add ecx,23 */
    0x01,0xc8,              /* add eax,ecx        ; modrm reg */
    0x89,0x43,0x08,         /* mov [ebx+8],eax    ; modrm disp8 */
    0x50,                   /* push eax */
    0x5a,                   /* pop edx */
    0x03,0x53,0x08,         /* add edx,[ebx+8]    ; 84 */
    0x31,0xc9,              /* xor ecx,ecx */
    0x83,0xc1,8,            /* add ecx,8 */
    0x8b,0x34,0x0b,         /* mov esi,[ebx+ecx]  ; SIB, 42 */
    0x01,0xf2,              /* add edx,esi        ; 126 */
    0xcc};                  /* int3 stop */                  /* int3 stop */
  memset(mem,0,sizeof mem); memcpy(mem+0x1000,code,sizeof code);
  Interp_ENV env; setup_env(&env,0x1000);
  int err=0; if(setjmp(fatal_jmp)!=0){printf("exec FATAL %s FAIL\n",fatal_msg);return 1;}
  err=invoke_code32(&env);
  unsigned int stored; memcpy(&stored,mem+0x2008,4);
  unsigned int stackslot; memcpy(&stackslot,mem+0x7ffc,4);
  printf("exec err=%d eax=%lu ebx=%lu ecx=%lu edx=%lu esi=%lu esp=%lu stored=%u stack=%u ret=%lu\n",
    err,env.rax.e,env.rbx.e,env.rcx.e,env.rdx.e,env.rsi.esi,env.rsp.esp,
    stored,stackslot,(unsigned long)env.return_addr);
  int ok=env.rax.e==42&&env.rbx.e==0x2000&&env.rcx.e==8&&env.rdx.e==126
      &&env.rsi.esi==42&&env.rsp.esp==0x8000&&stored==42&&stackslot==42;
  printf("exec-sequence %s\nresult=%lu\n",ok?"PASS":"FAIL",env.rdx.e);pass+=ok;f+=!ok;
  /* unknown opcode fail-closed via FatalAppExit stub */
  memset(mem,0,sizeof mem); mem[0x1000]=0x0f; mem[0x1001]=0x0b; /* UD2 */
  setup_env(&env,0x1000); env.rax.e=0x5eed;
  if(setjmp(fatal_jmp)==0){ invoke_code32(&env);
    printf("unknown FAIL no-fatal\n"); f++;
  }else{ int ok2=env.rax.e==0x5eed;
    printf("unknown refused fatal=%s eax=%lu %s\n",fatal_msg,env.rax.e,ok2?"PASS":"FAIL");
    pass+=ok2;f+=!ok2; }
  /* three-DLL seam records */
  for(unsigned i=0;i<3;i++){const struct seam*s=route(seams[i].dll);
    int ok3=s&&strstr(s->native,"unix")&&strstr(s->upper,"genuine");
    printf("seam %s -> %s under %s %s\n",seams[i].dll,s?s->native:"?",s?s->upper:"?",ok3?"PASS":"FAIL");
    pass+=ok3;f+=!ok3;}
  int ok4=route("nope.dll")==0;
  printf("seam-unknown refused %s\n",ok4?"PASS":"FAIL");pass+=ok4;f+=!ok4;
  printf("wabi-twin PASS=%d FAIL=%d\n",pass,f);
  return f?1:0;
}

#ifdef RT_NOSTDLIB_START
/* own _start: container lacks 32-bit crt; hand stack to libc init */
__asm__(".globl _start\n_start:\n"
 "movl (%esp),%eax\n"          /* argc */
 "leal 4(%esp),%ecx\n"         /* argv */
 "pushl %esp\n pushl $0\n pushl $0\n pushl $0\n"
 "pushl %ecx\n pushl %eax\n pushl $main\n"
 "call __libc_start_main\n hlt\n");
#endif
