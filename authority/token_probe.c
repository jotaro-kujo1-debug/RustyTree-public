#include <windows.h>
#include <winternl.h>
#include <stdio.h>
typedef LONG NTSTATUS_;
extern NTSTATUS_ WINAPI NtQueryInformationToken(HANDLE, TOKEN_INFORMATION_CLASS, void*, ULONG, ULONG*);
int main(void){
 HANDLE tok=NULL;
 if(!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok)){printf("OpenProcessToken failed %lu\n",GetLastError());return 1;}
 ULONG ret=0; DWORD session=0xdead;
 NTSTATUS_ st=NtQueryInformationToken(tok,(TOKEN_INFORMATION_CLASS)12,&session,sizeof(session),&ret);
 printf("TokenSessionId status=0x%08lx session=%lu ret=%lu\n",(unsigned long)st,session,ret);
 unsigned char buf[256]; ret=0;
 st=NtQueryInformationToken(tok,(TOKEN_INFORMATION_CLASS)25,buf,sizeof(buf),&ret);
 if(st==0){ TOKEN_MANDATORY_LABEL *tml=(TOKEN_MANDATORY_LABEL*)buf; SID *sid=(SID*)tml->Label.Sid;
   printf("TokenIntegrityLevel status=0x%08lx rid=%lu ret=%lu\n",(unsigned long)st,sid->SubAuthority[sid->SubAuthorityCount-1],ret);
 } else printf("TokenIntegrityLevel status=0x%08lx ret=%lu\n",(unsigned long)st,ret);
 unsigned char obuf[64]; ret=0;
 st=NtQueryInformationToken(tok,(TOKEN_INFORMATION_CLASS)17,obuf,sizeof(obuf),&ret);
 printf("TokenOrigin status=0x%08lx ret=%lu\n",(unsigned long)st,ret);
 printf("RustyTree token probe done\n");
 return 0;
}
