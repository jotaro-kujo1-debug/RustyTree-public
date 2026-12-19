/* RustyTree profile/save persistence probe (non-anti-cheat).
   Standard installer/launcher shape: token identity classes, HKCU,
   AppData/ProgramData writes, save/load round-trip, 5 cycles.
   wineserver owns token values, handles, access decisions; Rust
   nk-om validates/serializes TOKEN_* layouts. Neko local. */
#include <windows.h>
#include <winternl.h>
#include <shlobj.h>
#include <userenv.h>
#include <sddl.h>
#include <aclapi.h>
#include <stdio.h>
#include <string.h>

typedef NTSTATUS (WINAPI *NtQueryInformationToken_t)(HANDLE,TOKEN_INFORMATION_CLASS,PVOID,ULONG,PULONG);

static int fails;
#define CHECK(cond, ...) do{ if(!(cond)){ printf("FAIL "); printf(__VA_ARGS__); printf("\n"); fails++; } }while(0)

static int sid_valid(PSID s){
  if(!s||!IsValidSid(s)) return 0;
  return GetLengthSid(s)==(DWORD)(8+4*(*GetSidSubAuthorityCount(s)));
}
static void sid_str(PSID s,char*out,size_t n){
  char *p=NULL; if(ConvertSidToStringSidA(s,&p)){ snprintf(out,n,"%s",p); LocalFree(p);} else snprintf(out,n,"?");
}
static NTSTATUS query_tok(NtQueryInformationToken_t q,HANDLE tok,TOKEN_INFORMATION_CLASS cls,
                          void**out,ULONG*outlen){
  ULONG len=0; NTSTATUS st=q(tok,cls,NULL,0,&len);
  if(st!=(NTSTATUS)0xC0000023 && st!=(NTSTATUS)0xC0000004) return st;
  void *buf=malloc(len?len:1);
  st=q(tok,cls,buf,len,&len);
  if(st){ free(buf); return st; }
  *out=buf; *outlen=len; return 0;
}
static int write_file(const char*path,const void*data,DWORD len){
  HANDLE h=CreateFileA(path,GENERIC_WRITE,0,NULL,CREATE_ALWAYS,FILE_ATTRIBUTE_NORMAL,NULL);
  if(h==INVALID_HANDLE_VALUE) return 0;
  DWORD w=0; BOOL ok=WriteFile(h,data,len,&w,NULL); CloseHandle(h);
  return ok&&w==len;
}
static int read_file(const char*path,void*data,DWORD len){
  HANDLE h=CreateFileA(path,GENERIC_READ,0,NULL,OPEN_EXISTING,FILE_ATTRIBUTE_NORMAL,NULL);
  if(h==INVALID_HANDLE_VALUE) return 0;
  DWORD r=0; BOOL ok=ReadFile(h,data,len,&r,NULL); CloseHandle(h);
  return ok&&r==len;
}

int main(void){
  HMODULE ntdll=GetModuleHandleA("ntdll.dll");
  NtQueryInformationToken_t pQT=(NtQueryInformationToken_t)GetProcAddress(ntdll,"NtQueryInformationToken");
  HANDLE tok=NULL;
  if(!OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY|TOKEN_DUPLICATE,&tok)){
    printf("OpenProcessToken err=%lu\n",GetLastError()); return 1; }

  /* --- token identity classes (Rust-serialized, server-owned) --- */
  TOKEN_USER *tu=NULL; ULONG len=0; char sbuf[128];
  NTSTATUS st=query_tok(pQT,tok,TokenUser,(void**)&tu,&len);
  CHECK(st==0&&tu&&sid_valid(tu->User.Sid),"TokenUser st=0x%08lx",(unsigned long)st);
  if(tu){ sid_str(tu->User.Sid,sbuf,sizeof(sbuf));
    printf("token user sid=%s attrs=0x%lx len=%lu\n",sbuf,tu->User.Attributes,len); }

  TOKEN_OWNER *to=NULL;
  st=query_tok(pQT,tok,TokenOwner,(void**)&to,&len);
  CHECK(st==0&&to&&sid_valid(to->Owner),"TokenOwner st=0x%08lx",(unsigned long)st);
  if(to){ sid_str(to->Owner,sbuf,sizeof(sbuf)); printf("token owner sid=%s\n",sbuf); }

  TOKEN_GROUPS *tg=NULL;
  st=query_tok(pQT,tok,TokenGroups,(void**)&tg,&len);
  CHECK(st==0&&tg&&tg->GroupCount>0,"TokenGroups st=0x%08lx",(unsigned long)st);
  int groups_valid=1;
  if(tg) for(DWORD i=0;i<tg->GroupCount;i++) if(!sid_valid(tg->Groups[i].Sid)) groups_valid=0;
  CHECK(groups_valid,"TokenGroups all SIDs valid");
  if(tg) printf("token groups count=%lu len=%lu\n",tg->GroupCount,len);

  TOKEN_GROUPS *tl=NULL;
  st=query_tok(pQT,tok,TokenLogonSid,(void**)&tl,&len);
  CHECK(st==0&&tl&&tl->GroupCount==1&&sid_valid(tl->Groups[0].Sid),
        "TokenLogonSid st=0x%08lx count=%lu",(unsigned long)st,tl?tl->GroupCount:0);
  int logon_in_groups=0;
  if(tl&&tg) for(DWORD i=0;i<tg->GroupCount;i++)
    if(EqualSid(tg->Groups[i].Sid,tl->Groups[0].Sid)) logon_in_groups=1;
  CHECK(logon_in_groups,"logon SID present in TokenGroups");
  if(tl&&tl->GroupCount){ sid_str(tl->Groups[0].Sid,sbuf,sizeof(sbuf));
    printf("token logon sid=%s attrs=0x%lx\n",sbuf,tl->Groups[0].Attributes); }

  /* Privileges: count at 0, 12-byte entries at +4 (server layout). */
  BYTE *tp=NULL;
  st=query_tok(pQT,tok,TokenPrivileges,(void**)&tp,&len);
  DWORD priv_count=tp?*(DWORD*)tp:0;
  CHECK(st==0&&priv_count>0&&len==4+12*priv_count,
        "TokenPrivileges st=0x%08lx count=%lu len=%lu",(unsigned long)st,priv_count,len);
  printf("token privileges count=%lu len=%lu first_luid=%lu\n",priv_count,len,
         tp?*(DWORD*)(tp+4):0);

  TOKEN_DEFAULT_DACL *td=NULL;
  st=query_tok(pQT,tok,TokenDefaultDacl,(void**)&td,&len);
  CHECK(st==0&&td&&td->DefaultDacl,"TokenDefaultDacl st=0x%08lx",(unsigned long)st);
  int dacl_has_user=0,dacl_aces=0;
  if(td&&td->DefaultDacl){
    ACL *acl=td->DefaultDacl; dacl_aces=acl->AceCount;
    for(int i=0;i<acl->AceCount;i++){ ACCESS_ALLOWED_ACE *ace=NULL;
      if(GetAce(acl,i,(void**)&ace)&&ace->Header.AceType==ACCESS_ALLOWED_ACE_TYPE
         &&tu&&EqualSid(&ace->SidStart,tu->User.Sid)) dacl_has_user=1; }
  }
  CHECK(dacl_has_user,"default DACL contains TokenUser ACE");
  printf("token default_dacl aces=%d has_user=%d len=%lu\n",dacl_aces,dacl_has_user,len);

  TOKEN_MANDATORY_LABEL *tm=NULL;
  st=query_tok(pQT,tok,TokenIntegrityLevel,(void**)&tm,&len);
  DWORD rid=(tm&&sid_valid(tm->Label.Sid))?*GetSidSubAuthority(tm->Label.Sid,0):0;
  CHECK(st==0&&rid>0,"TokenIntegrityLevel st=0x%08lx rid=%lu",(unsigned long)st,rid);
  printf("token integrity rid=%lu attrs=0x%lx\n",rid,tm?tm->Label.Attributes:0);

  /* Deny leg: token handle without TOKEN_QUERY -> wineserver denies. */
  HANDLE tok_noq=NULL;
  if(OpenProcessToken(GetCurrentProcess(),TOKEN_DUPLICATE,&tok_noq)){
    ULONG l2=0; NTSTATUS dst=pQT(tok_noq,TokenUser,NULL,0,&l2);
    printf("token no-query deny st=0x%08lx\n",(unsigned long)dst);
    CHECK(dst==(NTSTATUS)0xC0000022,"no-TOKEN_QUERY denied by wineserver");
    CloseHandle(tok_noq);
  } else CHECK(0,"OpenProcessToken duplicate-only");

  /* --- profile paths --- */
  char profile[MAX_PATH]={0},appdata[MAX_PATH]={0},localappdata[MAX_PATH]={0},programdata[MAX_PATH]={0};
  DWORD psz=sizeof(profile);
  BOOL pok=GetUserProfileDirectoryA(tok,profile,&psz);
  SHGetFolderPathA(NULL,CSIDL_APPDATA,NULL,0,appdata);
  SHGetFolderPathA(NULL,CSIDL_LOCAL_APPDATA,NULL,0,localappdata);
  SHGetFolderPathA(NULL,CSIDL_COMMON_APPDATA,NULL,0,programdata);
  if(!programdata[0]) GetEnvironmentVariableA("ProgramData",programdata,sizeof(programdata));
  if(!programdata[0]) snprintf(programdata,sizeof(programdata),"C:\\ProgramData");
  printf("profile ok=%d path=%s\nappdata=%s\nlocalappdata=%s\nprogramdata=%s\n",
         pok,profile,appdata,localappdata,programdata);
  CHECK(pok&&profile[0],"user profile directory");
  CHECK(appdata[0]&&strstr(appdata,profile),"AppData under profile");
  CHECK(programdata[0],"ProgramData path");
  char ntuser[MAX_PATH]; snprintf(ntuser,sizeof(ntuser),"%s\\NTUSER.DAT",profile);
  DWORD ntattr=GetFileAttributesA(ntuser);
  printf("ntuser_dat=%s (Wine hive is prefix user.reg; HKCU write below is the binding proof)\n",
         ntattr==INVALID_FILE_ATTRIBUTES?"absent":"present");

  /* --- installer/launcher shape: HKCU + AppData save + ProgramData, 5 cycles --- */
  char appdir[MAX_PATH],savepath[MAX_PATH],pddir[MAX_PATH],sharedpath[MAX_PATH];
  snprintf(appdir,sizeof(appdir),"%s\\RustyTree",appdata);
  snprintf(savepath,sizeof(savepath),"%s\\save.dat",appdir);
  snprintf(pddir,sizeof(pddir),"%s\\RustyTree",programdata);
  snprintf(sharedpath,sizeof(sharedpath),"%s\\shared.dat",pddir);
  CreateDirectoryA(appdata,NULL); CreateDirectoryA(appdir,NULL);
  CreateDirectoryA(programdata,NULL); CreateDirectoryA(pddir,NULL);

  int cfails=0;
  for(int cycle=0;cycle<5;cycle++){
    int before=fails;
    HKEY hk=NULL; DWORD disp=0;
    LONG r=RegCreateKeyExA(HKEY_CURRENT_USER,"Software\\RustyTreeProfileProbe",0,NULL,0,
                           KEY_ALL_ACCESS,NULL,&hk,&disp);
    CHECK(r==ERROR_SUCCESS,"HKCU create cycle=%d r=%ld",cycle,r);
    DWORD val=0x52540000u+cycle;
    if(hk){ RegSetValueExA(hk,"SaveCycle",0,REG_DWORD,(BYTE*)&val,sizeof(val));
            RegSetValueExA(hk,"ProfilePath",0,REG_SZ,(BYTE*)profile,strlen(profile)+1);
            RegFlushKey(hk); RegCloseKey(hk); }
    /* reopen HKCU (NTUSER mapping) and read back exact */
    DWORD got=0,gsz=sizeof(got),gtype=0; char gpath[MAX_PATH]={0}; DWORD gps=sizeof(gpath);
    r=RegOpenKeyExA(HKEY_CURRENT_USER,"Software\\RustyTreeProfileProbe",0,KEY_READ,&hk);
    CHECK(r==ERROR_SUCCESS,"HKCU reopen cycle=%d",cycle);
    if(hk){ RegQueryValueExA(hk,"SaveCycle",NULL,&gtype,(BYTE*)&got,&gsz);
            RegQueryValueExA(hk,"ProfilePath",NULL,NULL,(BYTE*)gpath,&gps);
            RegCloseKey(hk); }
    CHECK(got==val&&gtype==REG_DWORD,"HKCU SaveCycle exact cycle=%d got=0x%lx",cycle,got);
    CHECK(strcmp(gpath,profile)==0,"HKCU ProfilePath exact cycle=%d",cycle);

    /* save file: deterministic bytes, exact round-trip */
    BYTE save[256]; for(int i=0;i<256;i++) save[i]=(BYTE)(i*7+cycle*31);
    memcpy(save,"RTSAVE01",8); *(DWORD*)(save+8)=val;
    CHECK(write_file(savepath,save,sizeof(save)),"AppData save write cycle=%d err=%lu",cycle,GetLastError());
    BYTE back[256]={0};
    CHECK(read_file(savepath,back,sizeof(back))&&memcmp(save,back,sizeof(save))==0,
          "AppData save/load exact cycle=%d",cycle);
    BYTE shared[64]; memset(shared,0xA0+cycle,sizeof(shared)); memcpy(shared,"RTSHARED",8);
    CHECK(write_file(sharedpath,shared,sizeof(shared)),"ProgramData write cycle=%d err=%lu",cycle,GetLastError());
    BYTE sback[64]={0};
    CHECK(read_file(sharedpath,sback,sizeof(sback))&&memcmp(shared,sback,sizeof(shared))==0,
          "ProgramData round-trip exact cycle=%d",cycle);
    printf("profile cycle=%d hkcu=0x%lx save_exact=%d cfail=%d\n",cycle,got,
           memcmp(save,back,sizeof(save))==0,fails-before);
    if(fails>before) cfails++;
  }
  printf("profile cycles=5 profile_fails=%d\n",cfails);

  /* Deny leg on save file: deny Everyone write -> open write fails
     (wineserver/unix access decision), read still works, restore. */
  PSECURITY_DESCRIPTOR psd=NULL;
  if(ConvertStringSecurityDescriptorToSecurityDescriptorA(
       "D:(D;;0x2;;;WD)(A;;FA;;;WD)",SDDL_REVISION_1,&psd,NULL)){
    BOOL set=SetFileSecurityA(savepath,DACL_SECURITY_INFORMATION,psd);
    HANDLE h=CreateFileA(savepath,GENERIC_WRITE,0,NULL,OPEN_EXISTING,0,NULL);
    DWORD err=GetLastError();
    printf("save deny-write set=%d open_write=%p err=%lu\n",set,(void*)h,err);
    CHECK(set&&h==INVALID_HANDLE_VALUE&&err==ERROR_ACCESS_DENIED,"save deny-write denied");
    if(h!=INVALID_HANDLE_VALUE) CloseHandle(h);
    BYTE back[256]={0};
    CHECK(read_file(savepath,back,sizeof(back)),"save read allowed under deny-write");
    LocalFree(psd); psd=NULL;
    if(ConvertStringSecurityDescriptorToSecurityDescriptorA(
         "D:(A;;FA;;;WD)",SDDL_REVISION_1,&psd,NULL)){
      SetFileSecurityA(savepath,DACL_SECURITY_INFORMATION,psd); LocalFree(psd);
    }
    BYTE save[256]; for(int i=0;i<256;i++) save[i]=(BYTE)(i*7+4*31);
    memcpy(save,"RTSAVE01",8); *(DWORD*)(save+8)=0x52540004u;
    CHECK(write_file(savepath,save,sizeof(save)),"save write restored");
  } else CHECK(0,"ConvertStringSecurityDescriptor deny");

  printf("profile_probe fails=%d\n",fails);
  return fails?1:0;
}
