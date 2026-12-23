/* Own glue. Upstream piece: TWIN intp32/dis8086.c (LGPL family,
   DOSEMU header), fetched pinned by build.sh, compiled unmodified. */
#include <stdio.h>
#include <string.h>
int dis_8086(unsigned int, const unsigned char*, unsigned char*, int,
             unsigned int*, unsigned int*, int, int);
static int check(const char*name,const unsigned char*code,int def,const char*want){
  unsigned char out[256]; unsigned int seg=0,off=0;
  int n=dis_8086(0x1000,code,out,def,&seg,&off,0,1);
  int ok = n>0 && strstr((char*)out,want)!=0;
  printf("%s n=%d out=[%s] %s\n",name,n,out,ok?"PASS":"FAIL");
  return ok?0:1;
}
int main(void){
  int f=0;
  const unsigned char mov_eax[]={0xb8,0x2a,0,0,0};      /* mov eax,42 */
  const unsigned char push_ebp[]={0x55};               /* push ebp */
  const unsigned char ret[]={0xc3};                    /* ret */
  const unsigned char xor_eax[]={0x31,0xc0};           /* xor eax,eax */
  f+=check("mov-eax-42",mov_eax,3,"mov");
  f+=check("push-ebp",push_ebp,3,"push");
  f+=check("ret",ret,3,"ret");
  f+=check("xor-eax",xor_eax,3,"xor");
  printf("wabi-twin PASS=%d FAIL=%d\n",4-f,f);
  return f?1:0;
}
