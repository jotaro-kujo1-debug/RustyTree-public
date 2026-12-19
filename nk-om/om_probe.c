#include <windows.h>
#include <winternl.h>
#include <stdio.h>
#include <string.h>
#ifndef DIRECTORY_QUERY
#define DIRECTORY_QUERY 0x0001
#endif
#ifndef DIRECTORY_ALL_ACCESS
#define DIRECTORY_ALL_ACCESS 0xF000F
#endif
typedef NTSTATUS (WINAPI *NtQueryObject_t)(HANDLE,OBJECT_INFORMATION_CLASS,PVOID,ULONG,PULONG);
typedef NTSTATUS (WINAPI *NtQueryInformationToken_t)(HANDLE,TOKEN_INFORMATION_CLASS,PVOID,ULONG,PULONG);
typedef NTSTATUS (WINAPI *NtSetInformationToken_t)(HANDLE,TOKEN_INFORMATION_CLASS,PVOID,ULONG);
typedef NTSTATUS (WINAPI *NtOpenDirectoryObject_t)(HANDLE*,ACCESS_MASK,const OBJECT_ATTRIBUTES*);
typedef struct { UNICODE_STRING ObjectName; UNICODE_STRING ObjectTypeName; } DIR_BASIC_INFO;
typedef NTSTATUS (WINAPI *NtQueryDirectoryObject_t)(HANDLE,DIR_BASIC_INFO*,ULONG,BOOLEAN,BOOLEAN,ULONG*,ULONG*);
typedef NTSTATUS (WINAPI *NtCreateKey_t)(HANDLE*,ACCESS_MASK,const OBJECT_ATTRIBUTES*,ULONG,const UNICODE_STRING*,ULONG,ULONG*);
typedef NTSTATUS (WINAPI *NtOpenKey_t)(HANDLE*,ACCESS_MASK,const OBJECT_ATTRIBUTES*);
typedef NTSTATUS (WINAPI *NtSetValueKey_t)(HANDLE,const UNICODE_STRING*,ULONG,ULONG,const void*,ULONG);
typedef NTSTATUS (WINAPI *NtQueryValueKey_t)(HANDLE,const UNICODE_STRING*,int,void*,ULONG,ULONG*);
typedef struct { ULONG TitleIndex; ULONG Type; ULONG DataLength; BYTE Data[1]; } KV_PARTIAL;
typedef NTSTATUS (WINAPI *NtEnumerateValueKey_t)(HANDLE,ULONG,int,void*,ULONG,ULONG*);
typedef NTSTATUS (WINAPI *NtQueryKey_t)(HANDLE,int,void*,ULONG,ULONG*);
typedef NTSTATUS (WINAPI *NtEnumerateKey_t)(HANDLE,ULONG,int,void*,ULONG,ULONG*);
typedef NTSTATUS (WINAPI *NtQuerySecurityObject_t)(HANDLE,SECURITY_INFORMATION,void*,ULONG,ULONG*);
typedef NTSTATUS (WINAPI *NtSetSecurityObject_t)(HANDLE,SECURITY_INFORMATION,void*);
typedef NTSTATUS (WINAPI *NtDeviceIoControlFile_t)(HANDLE,HANDLE,void*,void*,void*,ULONG,void*,ULONG,void*,ULONG);
typedef struct { LARGE_INTEGER LastWriteTime; ULONG TitleIndex; ULONG ClassOffset; ULONG ClassLength;
  ULONG SubKeys; ULONG MaxNameLen; ULONG MaxClassLen; ULONG Values; ULONG MaxValueNameLen;
  ULONG MaxValueDataLen; ULONG NameLength; WCHAR Name[1]; } KEY_FULL_INFO;
typedef struct { LARGE_INTEGER LastWriteTime; ULONG TitleIndex; ULONG NameLength; WCHAR Name[1]; } KEY_BASIC_INFO;
typedef struct { ULONG TitleIndex; ULONG Type; ULONG DataOffset; ULONG DataLength; ULONG NameLength; WCHAR Name[1]; } KV_FULL;
int main(void){
  HMODULE ntdll=GetModuleHandleA("ntdll.dll");
  NtQueryObject_t pQ=(NtQueryObject_t)GetProcAddress(ntdll,"NtQueryObject");
  NtQueryInformationToken_t pQT=(NtQueryInformationToken_t)GetProcAddress(ntdll,"NtQueryInformationToken");
  NtSetInformationToken_t pST=(NtSetInformationToken_t)GetProcAddress(ntdll,"NtSetInformationToken");
  NtOpenDirectoryObject_t pOD=(NtOpenDirectoryObject_t)GetProcAddress(ntdll,"NtOpenDirectoryObject");
  NtQueryDirectoryObject_t pQD=(NtQueryDirectoryObject_t)GetProcAddress(ntdll,"NtQueryDirectoryObject");
  NtCreateKey_t pCK=(NtCreateKey_t)GetProcAddress(ntdll,"NtCreateKey");
  NtOpenKey_t pOK=(NtOpenKey_t)GetProcAddress(ntdll,"NtOpenKey");
  NtSetValueKey_t pSV=(NtSetValueKey_t)GetProcAddress(ntdll,"NtSetValueKey");
  NtQueryValueKey_t pQV=(NtQueryValueKey_t)GetProcAddress(ntdll,"NtQueryValueKey");
  NtEnumerateValueKey_t pEV=(NtEnumerateValueKey_t)GetProcAddress(ntdll,"NtEnumerateValueKey");
  NtQueryKey_t pQK=(NtQueryKey_t)GetProcAddress(ntdll,"NtQueryKey");
  NtEnumerateKey_t pEK=(NtEnumerateKey_t)GetProcAddress(ntdll,"NtEnumerateKey");
  NtQuerySecurityObject_t pQSD=(NtQuerySecurityObject_t)GetProcAddress(ntdll,"NtQuerySecurityObject");
  NtSetSecurityObject_t pSSD=(NtSetSecurityObject_t)GetProcAddress(ntdll,"NtSetSecurityObject");
  NtDeviceIoControlFile_t pIOCTL=(NtDeviceIoControlFile_t)GetProcAddress(ntdll,"NtDeviceIoControlFile");
  int fails=0;
  HANDLE ev=CreateEventA(NULL,FALSE,FALSE,"RustyTreeTestEvent");
  if(!ev){printf("CreateEvent failed %lu\n",GetLastError());return 1;}
  /* om.c pattern: basic NULL/0 mismatch, then success */
  ULONG len=0; NTSTATUS st=pQ(ev,ObjectBasicInformation,NULL,0,&len);
  printf("basic short status=0x%08lx len=%lu\n",(unsigned long)st,len);
  if(st!=(NTSTATUS)0xC0000004||len!=sizeof(OBJECT_BASIC_INFORMATION)) fails++;
  OBJECT_BASIC_INFORMATION info; memset(&info,0xFF,sizeof(info)); len=0;
  st=pQ(ev,ObjectBasicInformation,&info,sizeof(info),&len);
  printf("basic status=0x%08lx len=%lu granted=0x%lx handlecount=%lu pointercount=%lu attrs=0x%lx\n",
    (unsigned long)st,len,info.GrantedAccess,info.HandleCount,info.PointerCount,info.Attributes);
  if(st||len<sizeof(info)||!info.GrantedAccess) fails++;
  /* name two-call */
  char buf[512]; len=0;
  st=pQ(ev,ObjectNameInformation,buf,0,&len);
  printf("name short status=0x%08lx len=%lu\n",(unsigned long)st,len);
  if(st!=(NTSTATUS)0xC0000004||len<=16) fails++;
  ULONG namereq=len;
  len=0; st=pQ(ev,ObjectNameInformation,buf,namereq-2,&len);
  printf("name short-by-2 status=0x%08lx len=%lu req=%lu\n",(unsigned long)st,len,namereq);
  if(st!=(NTSTATUS)0xC0000004||len!=namereq) fails++;
  len=0; st=pQ(ev,ObjectNameInformation,buf,namereq,&len);
  if(st||len!=namereq) fails++;
  OBJECT_NAME_INFORMATION *ni=(OBJECT_NAME_INFORMATION*)buf;
  printf("name status=0x%08lx len=%lu namelen=%u maxlen=%u name=%.*ls\n",
    (unsigned long)st,len,ni->Name.Length,ni->Name.MaximumLength,
    ni->Name.Length/2,ni->Name.Buffer);
  if(st||ni->Name.MaximumLength!=ni->Name.Length+2) fails++;
  if(!wcsstr(ni->Name.Buffer,L"RustyTreeTestEvent")) fails++;

  /* handle-count baseline: dup raises, close returns to baseline */
  ULONG basehc=info.HandleCount;
  HANDLE ev2=NULL;
  if(!DuplicateHandle(GetCurrentProcess(),ev,GetCurrentProcess(),&ev2,0,FALSE,DUPLICATE_SAME_ACCESS)) fails++;
  OBJECT_BASIC_INFORMATION info2; len=0;
  st=pQ(ev,ObjectBasicInformation,&info2,sizeof(info2),&len);
  printf("handlecount baseline=%lu after-dup=%lu\n",basehc,info2.HandleCount);
  if(st||info2.HandleCount!=basehc+1) fails++;
  CloseHandle(ev2);
  len=0; st=pQ(ev,ObjectBasicInformation,&info2,sizeof(info2),&len);
  printf("handlecount after-close=%lu (baseline %lu)\n",info2.HandleCount,basehc);
  if(st||info2.HandleCount!=basehc) fails++;
  /* repeated open/query/close cycles: baseline every cycle */
  int cycles=5, cycle_fails=0;
  for(int i=0;i<cycles;i++){
    HANDLE dup=NULL;
    if(!DuplicateHandle(GetCurrentProcess(),ev,GetCurrentProcess(),&dup,0,FALSE,DUPLICATE_SAME_ACCESS)){cycle_fails++;break;}
    OBJECT_BASIC_INFORMATION ci; ULONG cl=0;
    if(pQ(ev,ObjectBasicInformation,&ci,sizeof(ci),&cl)||ci.HandleCount!=basehc+1) cycle_fails++;
    CloseHandle(dup);
    cl=0;
    if(pQ(ev,ObjectBasicInformation,&ci,sizeof(ci),&cl)||ci.HandleCount!=basehc) cycle_fails++;
  }
  printf("handle cycles=%d cycle_fails=%d baseline=%lu\n",cycles,cycle_fails,basehc);
  fails+=cycle_fails;
  /* TokenSessionId roundtrip */
  HANDLE tok=NULL;
  if(!OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY|TOKEN_ADJUST_DEFAULT,&tok)){
    printf("OpenProcessToken failed %lu\n",GetLastError()); return 1;}
  DWORD sid=0xFFFFFFFF,ret=0;
  st=pQT(tok,TokenSessionId,&sid,sizeof(sid),&ret);
  printf("token session query status=0x%08lx session=%lu ret=%lu\n",(unsigned long)st,sid,ret);
  DWORD newsid=1;
  st=pST(tok,TokenSessionId,&newsid,sizeof(newsid));
  printf("token session set=1 status=0x%08lx\n",(unsigned long)st);
  if(st) fails++;
  sid=0xFFFFFFFF;
  st=pQT(tok,TokenSessionId,&sid,sizeof(sid),&ret);
  printf("token session requery status=0x%08lx session=%lu\n",(unsigned long)st,sid);
  if(st||sid!=1) fails++;

  /* session 0 roundtrip, then restore 1 (not hardcoded) */
  newsid=0; st=pST(tok,TokenSessionId,&newsid,sizeof(newsid));
  printf("token session set=0 status=0x%08lx\n",(unsigned long)st);
  if(st) fails++;
  sid=0xFFFFFFFF; st=pQT(tok,TokenSessionId,&sid,sizeof(sid),&ret);
  printf("token session requery0 status=0x%08lx session=%lu\n",(unsigned long)st,sid);
  if(st||sid!=0) fails++;
  newsid=1; st=pST(tok,TokenSessionId,&newsid,sizeof(newsid));
  sid=0xFFFFFFFF; st=pQT(tok,TokenSessionId,&sid,sizeof(sid),&ret);
  printf("token session restore1 session=%lu\n",sid);
  if(st||sid!=1) fails++;
  /* no TOKEN_ADJUST_DEFAULT -> denied */
  HANDLE tok2=NULL;
  OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY,&tok2);
  DWORD sid2=7;
  st=pST(tok2,TokenSessionId,&sid2,sizeof(sid2));
  printf("token session set no-adjust status=0x%08lx (expect c0000022)\n",(unsigned long)st);
  if(st!=(NTSTATUS)0xC0000022) fails++;
  /* Regression: deny must come from wineserver TOKEN_ADJUST_DEFAULT check,
     not the Rust adapter (adapter has no token path). Behavioural proof:
     denied set leaves session unchanged, and the adjust-capable token
     still sets successfully afterwards. */
  sid=0xFFFFFFFF; st=pQT(tok,TokenSessionId,&sid,sizeof(sid),&ret);
  printf("token session after-denied session=%lu (expect 1, unchanged)\n",sid);
  if(st||sid!=1) fails++;
  newsid=1; st=pST(tok,TokenSessionId,&newsid,sizeof(newsid));
  printf("token session adjust-after-denied status=0x%08lx (expect 0)\n",(unsigned long)st);
  if(st) fails++;
  /* Session namespace: NtOpenDirectoryObject allowlist prefix only.
     Adapter (tree.rs) validates \Sessions\<id>\BaseNamedObjects;
     wineserver opens and owns the handle. */
  {
    UNICODE_STRING dn; OBJECT_ATTRIBUTES oa; HANDLE dir=NULL;
    RtlInitUnicodeString(&dn,L"\\Sessions\\1\\BaseNamedObjects");
    InitializeObjectAttributes(&oa,&dn,0,NULL,NULL);
    st=pOD(&dir,DIRECTORY_QUERY,&oa);
    printf("open \\Sessions\\1\\BaseNamedObjects status=0x%08lx handle=%p\n",(unsigned long)st,dir);
    if(st||!dir) fails++;
    if(dir){
      char nbuf[512]; ULONG nl=0;
      st=pQ(dir,ObjectNameInformation,nbuf,0,&nl);
      printf("dir name short status=0x%08lx len=%lu\n",(unsigned long)st,nl);
      if(st!=(NTSTATUS)0xC0000004||nl<=16) fails++;
      ULONG nreq=nl; nl=0; st=pQ(dir,ObjectNameInformation,nbuf,nreq,&nl);
      OBJECT_NAME_INFORMATION *dni=(OBJECT_NAME_INFORMATION*)nbuf;
      printf("dir name status=0x%08lx len=%lu name=%.*ls\n",(unsigned long)st,nl,
        dni->Name.Length/2,dni->Name.Buffer);
      if(st||nl!=nreq||!wcsstr(dni->Name.Buffer,L"BaseNamedObjects")) fails++;
      /* repeated directory open/close cycles */
      int dfails=0;
      for(int i=0;i<5;i++){
        HANDLE d2=NULL;
        if(pOD(&d2,DIRECTORY_QUERY,&oa)||!d2){dfails++;break;}
        CloseHandle(d2);
      }
      printf("checkpoint fails=%d\n",fails); printf("checkpoint dir fails=%d\n",fails); printf("dir cycles=5 dir_cycle_fails=%d\n",dfails);
      fails+=dfails;
      /* NtQueryDirectoryObject enumeration: wineserver owns entries,
         Rust translator packs DIRECTORY_BASIC_INFORMATION. 5 cycles:
         full scan finds RustyTreeTestEvent/Event, single-entry resume
         advances context, short buffer honest, bogus handle denied. */
      {
        int qfails=0;
        for(int cyc=0;cyc<5;cyc++){
          static char ebuf[65536];
          ULONG ctx=0, rsz=0; int found=0, seen=0;
          st=pQD(dir,(DIR_BASIC_INFO*)ebuf,sizeof(ebuf),FALSE,TRUE,&ctx,&rsz);
          if(st && st!=(NTSTATUS)0x80000005) qfails++;
          for(DIR_BASIC_INFO *e=(DIR_BASIC_INFO*)ebuf; e->ObjectName.Buffer; e++){
            seen++;
            if(e->ObjectName.Length==36 && !wcsncmp(e->ObjectName.Buffer,L"RustyTreeTestEvent",18)
               && e->ObjectTypeName.Length==10 && !wcsncmp(e->ObjectTypeName.Buffer,L"Event",5))
              found=1;
            if(seen>10000){qfails++;break;}
          }
          if(!found||!seen) qfails++;
          if(cyc==0) printf("dirquery full status=0x%08lx seen=%d found=%d ctx=%lu rsz=%lu\n",
            (unsigned long)st,seen,found,ctx,rsz);
          /* single-entry + resume */
          ULONG ctx1=0,rsz1=0;
          st=pQD(dir,(DIR_BASIC_INFO*)ebuf,sizeof(ebuf),TRUE,TRUE,&ctx1,&rsz1);
          DIR_BASIC_INFO *e0=(DIR_BASIC_INFO*)ebuf;
          if(st||ctx1!=1||!e0->ObjectName.Buffer) qfails++;
          ULONG ctx2=ctx1,rsz2=0;
          st=pQD(dir,(DIR_BASIC_INFO*)ebuf,sizeof(ebuf),TRUE,FALSE,&ctx2,&rsz2);
          if(st && st!=(NTSTATUS)0x80000006) qfails++;
          if(st==0 && ctx2!=2) qfails++;
          if(cyc==0) printf("dirquery single ctx=%lu resume status=0x%08lx ctx2=%lu\n",ctx1,(unsigned long)st,ctx2);
          /* short buffer: single entry, no room -> BUFFER_TOO_SMALL + req */
          ULONG ctx3=0,rsz3=0;
          st=pQD(dir,(DIR_BASIC_INFO*)ebuf,32,TRUE,TRUE,&ctx3,&rsz3);
          if(st!=(NTSTATUS)0xC0000023||rsz3<=32) qfails++;
          if(cyc==0) printf("dirquery short status=0x%08lx rsz=%lu\n",(unsigned long)st,rsz3);
          /* bogus handle: wineserver denies before Rust packing */
          ULONG ctx4=0,rsz4=0;
          st=pQD((HANDLE)0xDEAD,(DIR_BASIC_INFO*)ebuf,sizeof(ebuf),TRUE,TRUE,&ctx4,&rsz4);
          if(st!=(NTSTATUS)0xC0000008) qfails++;
          if(cyc==0) printf("dirquery bogus status=0x%08lx\n",(unsigned long)st);
        }
        printf("checkpoint dirquery fails=%d\n",fails); printf("dirquery cycles=5 dirquery_fails=%d\n",qfails);
        fails+=qfails;
      }
      CloseHandle(dir);
    }
    /* malformed session id: adapter rejects before server */
    RtlInitUnicodeString(&dn,L"\\Sessions\\abc\\BaseNamedObjects");
    InitializeObjectAttributes(&oa,&dn,0,NULL,NULL);
    dir=NULL; st=pOD(&dir,DIRECTORY_QUERY,&oa);
    printf("open \\Sessions\\abc\\BaseNamedObjects status=0x%08lx (expect c0000034)\n",(unsigned long)st);
    if(st!=(NTSTATUS)0xC0000034||dir) fails++;
    /* outside allowlist prefix: untouched Wine path */
    RtlInitUnicodeString(&dn,L"\\BaseNamedObjects");
    InitializeObjectAttributes(&oa,&dn,0,NULL,NULL);
    dir=NULL; st=pOD(&dir,DIRECTORY_QUERY,&oa);
    printf("open \\BaseNamedObjects (non-allowlist) status=0x%08lx handle=%p\n",(unsigned long)st,dir);
    if(dir) CloseHandle(dir);
  }

  /* Registry test key: exact \Registry\Machine\Software\NKTest allowlist.
     Adapter ensures tree.rs directory entry only; Wine registry backend
     owns key handle, value storage, access. */
  {
    UNICODE_STRING kn, vn; OBJECT_ATTRIBUTES oa; HANDLE key=NULL; ULONG dispos=0;
    RtlInitUnicodeString(&kn,L"\\Registry\\Machine\\Software\\NKTest");
    InitializeObjectAttributes(&oa,&kn,OBJ_CASE_INSENSITIVE,NULL,NULL);
    st=pCK(&key,KEY_ALL_ACCESS,&oa,0,NULL,0,&dispos);
    printf("reg create NKTest status=0x%08lx handle=%p dispos=%lu\n",(unsigned long)st,key,dispos);
    if(st||!key) fails++;
    if(key){
      DWORD answer=16384;
      RtlInitUnicodeString(&vn,L"Answer");
      st=pSV(key,&vn,0,REG_DWORD,&answer,sizeof(answer));
      printf("reg set Answer=16384 status=0x%08lx\n",(unsigned long)st);
      if(st) fails++;
      char vbuf[256]; ULONG vl=0;
      st=pQV(key,&vn,2/*KeyValuePartialInformation*/,vbuf,0,&vl);
      printf("reg query short status=0x%08lx len=%lu\n",(unsigned long)st,vl);
      if(st!=(NTSTATUS)0xC0000023||vl<16) fails++; /* registry: STATUS_BUFFER_TOO_SMALL */
      ULONG vreq=vl; vl=0;
      st=pQV(key,&vn,2,vbuf,vreq,&vl);
      KV_PARTIAL *kv=(KV_PARTIAL*)vbuf;
      DWORD got=0; if(vl>=16) memcpy(&got,kv->Data,4);
      printf("reg query status=0x%08lx len=%lu type=%lu datalen=%lu value=%lu\n",
        (unsigned long)st,vl,kv->Type,kv->DataLength,got);
      if(st||kv->Type!=REG_DWORD||got!=16384) fails++;
      OBJECT_BASIC_INFORMATION kbi; ULONG kl=0;
      st=pQ(key,ObjectBasicInformation,&kbi,sizeof(kbi),&kl);
      printf("reg key basic status=0x%08lx handlecount=%lu granted=0x%lx\n",
        (unsigned long)st,kbi.HandleCount,kbi.GrantedAccess);
      if(st||kbi.HandleCount!=1) fails++;
      CloseHandle(key); key=NULL;
      /* reopen through NtOpenKey allowlist, 5 open/query/close cycles */
      int rfails=0;
      for(int i=0;i<5;i++){
        HANDLE k2=NULL;
        if(pOK(&k2,KEY_QUERY_VALUE,&oa)||!k2){rfails++;break;}
        char vb[256]; ULONG l2=0;
        if(pQV(k2,&vn,2,vb,sizeof(vb),&l2)){rfails++;}
        else { DWORD g2=0; memcpy(&g2,((KV_PARTIAL*)vb)->Data,4); if(g2!=16384) rfails++; }
        OBJECT_BASIC_INFORMATION bi2; ULONG bl=0;
        if(pQ(k2,ObjectBasicInformation,&bi2,sizeof(bi2),&bl)||bi2.HandleCount!=1) rfails++;
        CloseHandle(k2);
      }
      printf("checkpoint reg fails=%d\n",fails); printf("reg cycles=5 reg_cycle_fails=%d\n",rfails);
      fails+=rfails;
    }
    /* outside allowlist: untouched Wine path still opens parent */
    RtlInitUnicodeString(&kn,L"\\Registry\\Machine\\Software");
    InitializeObjectAttributes(&oa,&kn,OBJ_CASE_INSENSITIVE,NULL,NULL);
    key=NULL; st=pOK(&key,KEY_QUERY_VALUE,&oa);
    printf("reg open Software (non-allowlist) status=0x%08lx handle=%p\n",(unsigned long)st,key);
    if(st||!key) fails++;
    if(key) CloseHandle(key);
  }

  /* Dynamic session namespace beyond 1: validated ids created in
     wineserver on first open, then open normally. */
  {
    const WCHAR *paths[] = {L"\\Sessions\\0\\BaseNamedObjects",
                            L"\\Sessions\\2\\BaseNamedObjects",
                            L"\\Sessions\\42\\BaseNamedObjects"};
    for (int i=0;i<3;i++){
      UNICODE_STRING dn; OBJECT_ATTRIBUTES oa; HANDLE dir=NULL;
      RtlInitUnicodeString(&dn,paths[i]);
      InitializeObjectAttributes(&oa,&dn,0,NULL,NULL);
      st=pOD(&dir,DIRECTORY_QUERY,&oa);
      printf("dyn open %ls status=0x%08lx handle=%p\n",paths[i],(unsigned long)st,dir);
      if(st||!dir) fails++;
      if(dir){
        char nbuf[512]; ULONG nl=0;
        st=pQ(dir,ObjectNameInformation,nbuf,sizeof(nbuf),&nl);
        OBJECT_NAME_INFORMATION *dni=(OBJECT_NAME_INFORMATION*)nbuf;
        printf("dyn name status=0x%08lx name=%.*ls\n",(unsigned long)st,
          dni->Name.Length/2,dni->Name.Buffer);
        if(st||!(wcsstr(dni->Name.Buffer,paths[i]+10)||!wcscmp(dni->Name.Buffer,L"\\BaseNamedObjects"))) fails++;
        CloseHandle(dir); dir=NULL;
        /* second open: exists now, plain open path */
        st=pOD(&dir,DIRECTORY_QUERY,&oa);
        printf("dyn reopen %ls status=0x%08lx handle=%p\n",paths[i],(unsigned long)st,dir);
        if(st||!dir) fails++;
        if(dir) CloseHandle(dir);
      }
    }
    /* named object inside dynamic session 42, via RootDirectory */
    UNICODE_STRING dn; OBJECT_ATTRIBUTES oa; HANDLE dir=NULL;
    RtlInitUnicodeString(&dn,L"\\Sessions\\42\\BaseNamedObjects");
    InitializeObjectAttributes(&oa,&dn,0,NULL,NULL);
    st=pOD(&dir,DIRECTORY_ALL_ACCESS,&oa);
    if(st||!dir) fails++;
    if(dir){
      UNICODE_STRING en; OBJECT_ATTRIBUTES ea;
      RtlInitUnicodeString(&en,L"RustyTreeDynEvent");
      InitializeObjectAttributes(&ea,&en,0,dir,NULL);
      /* NtCreateEvent via kernelbase CreateEvent with full path instead */
      HANDLE ev42=CreateEventW(NULL,FALSE,FALSE,L"Session\\42\\RustyTreeDynEvent");
      printf("dyn session42 CreateEvent handle=%p err=%lu\n",ev42,GetLastError());
      if(ev42) CloseHandle(ev42);
      CloseHandle(dir);
    }
  }

  /* Registry subkey + multi-value + enumerate + set_sd boundary.
     Adapter validates NKTest subtree names (tree.rs entries only);
     Wine backend owns key handles, values, descriptor (copy in/out). */
  {
    UNICODE_STRING kn, vn; OBJECT_ATTRIBUTES oa; HANDLE sub=NULL; ULONG dispos=0;
    RtlInitUnicodeString(&kn,L"\\Registry\\Machine\\Software\\NKTest\\Sub");
    InitializeObjectAttributes(&oa,&kn,OBJ_CASE_INSENSITIVE,NULL,NULL);
    HANDLE sub_parent=NULL;
    st=pCK(&sub_parent,KEY_ALL_ACCESS,&oa,0,NULL,0,&dispos);
    printf("reg create NKTest\\Sub status=0x%08lx dispos=%lu\n",(unsigned long)st,dispos);
    if(st||!sub_parent) fails++;
    if(sub_parent) CloseHandle(sub_parent);
    RtlInitUnicodeString(&kn,L"\\Registry\\Machine\\Software\\NKTest\\Sub\\Deep");
    InitializeObjectAttributes(&oa,&kn,OBJ_CASE_INSENSITIVE,NULL,NULL);
    st=pCK(&sub,KEY_ALL_ACCESS,&oa,0,NULL,0,&dispos);
    printf("reg create NKTest\\Sub\\Deep status=0x%08lx handle=%p dispos=%lu\n",
      (unsigned long)st,sub,dispos);
    if(st||!sub) fails++;
    if(sub){
      DWORD dw=42; unsigned long long qw=0x1122334455667788ULL;
      const WCHAR *sz=L"RustyTree"; BYTE bin[4]={0xDE,0xAD,0xBE,0xEF};
      struct { const WCHAR *name; ULONG type; const void *data; ULONG len; } vals[] = {
        {L"DwordVal",REG_DWORD,&dw,4},
        {L"QwordVal",REG_QWORD,&qw,8},
        {L"SzVal",REG_SZ,sz,20},
        {L"BinVal",REG_BINARY,bin,4},
      };
      for(int i=0;i<4;i++){
        RtlInitUnicodeString(&vn,vals[i].name);
        st=pSV(sub,&vn,0,vals[i].type,vals[i].data,vals[i].len);
        printf("reg sub set %ls type=%lu status=0x%08lx\n",vals[i].name,vals[i].type,(unsigned long)st);
        if(st) fails++;
      }
      /* query each back, type+data exact */
      for(int i=0;i<4;i++){
        char vb[256]; ULONG vl=0;
        RtlInitUnicodeString(&vn,vals[i].name);
        st=pQV(sub,&vn,2,vb,sizeof(vb),&vl);
        KV_PARTIAL *kv=(KV_PARTIAL*)vb;
        int ok = !st && kv->Type==vals[i].type && kv->DataLength==vals[i].len &&
                 !memcmp(kv->Data,vals[i].data,vals[i].len);
        printf("reg sub query %ls status=0x%08lx type=%lu datalen=%lu ok=%d\n",
          vals[i].name,(unsigned long)st,kv->Type,kv->DataLength,ok);
        if(!ok) fails++;
      }
      /* KeyFullInformation counts */
      char kb[512]; ULONG kl=0;
      st=pQK(sub,2/*KeyFullInformation*/,kb,sizeof(kb),&kl);
      KEY_FULL_INFO *kfi=(KEY_FULL_INFO*)kb;
      printf("reg sub fullinfo status=0x%08lx subkeys=%lu values=%lu maxvalname=%lu maxvaldata=%lu\n",
        (unsigned long)st,kfi->SubKeys,kfi->Values,kfi->MaxValueNameLen,kfi->MaxValueDataLen);
      if(st||kfi->Values<4) fails++;
      /* enumerate values until NO_MORE_ENTRIES */
      int seen=0;
      for(ULONG idx=0;;idx++){
        char eb[512]; ULONG el=0;
        st=pEV(sub,idx,1/*KeyValueFullInformation*/,eb,sizeof(eb),&el);
        if(st==(NTSTATUS)0x8000001A) break; /* STATUS_NO_MORE_ENTRIES */
        if(st){ printf("reg enum value idx=%lu status=0x%08lx\n",idx,(unsigned long)st); fails++; break; }
        KV_FULL *kvf=(KV_FULL*)eb; seen++;
        printf("reg enum value idx=%lu name=%.*ls type=%lu datalen=%lu\n",
          idx,(int)(kvf->NameLength/2),kvf->Name,kvf->Type,kvf->DataLength);
        if(idx>16){ fails++; break; }
      }
      printf("reg enum values seen=%d\n",seen);
      if(seen<4) fails++;
      /* enumerate subkeys of NKTest: Sub must appear */
      HANDLE parent=NULL;
      RtlInitUnicodeString(&kn,L"\\Registry\\Machine\\Software\\NKTest");
      InitializeObjectAttributes(&oa,&kn,OBJ_CASE_INSENSITIVE,NULL,NULL);
      st=pOK(&parent,KEY_ENUMERATE_SUB_KEYS,&oa);
      if(st||!parent) fails++;
      int found_sub=0;
      if(parent){
        for(ULONG idx=0;;idx++){
          char eb[512]; ULONG el=0;
          st=pEK(parent,idx,0/*KeyBasicInformation*/,eb,sizeof(eb),&el);
          if(st==(NTSTATUS)0x8000001A) break;
          if(st){ fails++; break; }
          KEY_BASIC_INFO *kbi2=(KEY_BASIC_INFO*)eb;
          printf("reg enum subkey idx=%lu name=%.*ls\n",idx,(int)(kbi2->NameLength/2),kbi2->Name);
          if(kbi2->NameLength==6 && !wcsncmp(kbi2->Name,L"Sub",3)) found_sub=1;
          if(idx>16){ fails++; break; }
        }
        CloseHandle(parent);
      }
      printf("reg enum found_sub=%d\n",found_sub);
      if(!found_sub) fails++;

      /* set_sd boundary: descriptor bytes copy out / copy in only.
         wineserver owns the stored descriptor; adapter stores nothing. */
      ULONG sdl=0;
      st=pQSD(sub,DACL_SECURITY_INFORMATION,NULL,0,&sdl);
      printf("sd query short status=0x%08lx len=%lu\n",(unsigned long)st,sdl);
      if(st!=(NTSTATUS)0xC0000023||!sdl) fails++; /* BUFFER_TOO_SMALL */
      BYTE *sd1=malloc(sdl); ULONG sdl1=0;
      st=pQSD(sub,DACL_SECURITY_INFORMATION,sd1,sdl,&sdl1);
      printf("sd query status=0x%08lx len=%lu rev=%u control=0x%x\n",
        (unsigned long)st,sdl1,sd1[0],*(USHORT*)(sd1+2));
      if(st||sdl1!=sdl) fails++;
      /* set the same descriptor back (copy-in), query again, compare */
      st=pSSD(sub,DACL_SECURITY_INFORMATION,sd1);
      printf("sd set same status=0x%08lx\n",(unsigned long)st);
      if(st) fails++;
      BYTE *sd2=malloc(sdl); ULONG sdl2=0;
      st=pQSD(sub,DACL_SECURITY_INFORMATION,sd2,sdl,&sdl2);
      int sd_same = !st && sdl2==sdl1 && !memcmp(sd1,sd2,sdl1);
      printf("sd requery status=0x%08lx len=%lu same=%d\n",(unsigned long)st,sdl2,sd_same);
      if(!sd_same) fails++;
      /* handle without WRITE_DAC: deny must come from wineserver */
      HANDLE sub_ro=NULL;
      RtlInitUnicodeString(&kn,L"\\Registry\\Machine\\Software\\NKTest\\Sub\\Deep");
      InitializeObjectAttributes(&oa,&kn,OBJ_CASE_INSENSITIVE,NULL,NULL);
      st=pOK(&sub_ro,KEY_QUERY_VALUE,&oa);
      if(st||!sub_ro) fails++;
      if(sub_ro){
        st=pSSD(sub_ro,DACL_SECURITY_INFORMATION,sd1);
        printf("sd set no-write-dac status=0x%08lx (expect c0000022)\n",(unsigned long)st);
        if(st!=(NTSTATUS)0xC0000022) fails++;
        CloseHandle(sub_ro);
      }
      /* invalid descriptor: honest error, stored SD unchanged */
      BYTE bad_sd[20]; memset(bad_sd,0xFF,sizeof(bad_sd));
      st=pSSD(sub,DACL_SECURITY_INFORMATION,bad_sd);
      printf("sd set invalid status=0x%08lx (expect error)\n",(unsigned long)st);
      if(!st) fails++;
      ULONG sdl3=0; BYTE *sd3=malloc(sdl);
      st=pQSD(sub,DACL_SECURITY_INFORMATION,sd3,sdl,&sdl3);
      int sd_unchanged = !st && sdl3==sdl1 && !memcmp(sd1,sd3,sdl1);
      printf("sd after-invalid unchanged=%d\n",sd_unchanged);
      if(!sd_unchanged) fails++;
      free(sd1); free(sd2); free(sd3);
      CloseHandle(sub); sub=NULL;
      /* 5 subkey open/query/close cycles, handlecount baseline 1 */
      int sfails=0;
      RtlInitUnicodeString(&vn,L"DwordVal");
      for(int i=0;i<5;i++){
        HANDLE k2=NULL;
        if(pOK(&k2,KEY_QUERY_VALUE,&oa)||!k2){sfails++;break;}
        char vb[256]; ULONG l2=0;
        if(pQV(k2,&vn,2,vb,sizeof(vb),&l2)) sfails++;
        else { DWORD g=0; memcpy(&g,((KV_PARTIAL*)vb)->Data,4); if(g!=42) sfails++; }
        OBJECT_BASIC_INFORMATION bi; ULONG bl=0;
        if(pQ(k2,ObjectBasicInformation,&bi,sizeof(bi),&bl)||bi.HandleCount!=1) sfails++;
        CloseHandle(k2);
      }
      printf("reg sub cycles=5 sub_cycle_fails=%d\n",sfails);
      fails+=sfails;
    }
    /* malformed subkey path: adapter rejects before server */
    RtlInitUnicodeString(&kn,L"\\Registry\\Machine\\Software\\NKTest\\..\\Evil");
    InitializeObjectAttributes(&oa,&kn,OBJ_CASE_INSENSITIVE,NULL,NULL);
    HANDLE bad=NULL; st=pCK(&bad,KEY_ALL_ACCESS,&oa,0,NULL,0,&dispos);
    printf("reg create NKTest\\..\\Evil status=0x%08lx (expect c0000033)\n",(unsigned long)st);
    if(st!=(NTSTATUS)0xC0000033||bad) fails++;
    if(bad) CloseHandle(bad);
  }

  /* TokenIntegrityLevel: Rust formats/parses mandatory label,
     wineserver owns label + TOKEN_ADJUST_DEFAULT + raise decision. */
  {
    char tbuf[64]; ULONG tret=0;
    st=pQT(tok,TokenIntegrityLevel,tbuf,10,&tret);
    printf("integrity short status=0x%08lx len=%lu (expect c0000023/28)\n",(unsigned long)st,tret);
    if(st!=(NTSTATUS)0xC0000023||tret!=28) fails++;
    tret=0; st=pQT(tok,TokenIntegrityLevel,tbuf,sizeof(tbuf),&tret);
    TOKEN_MANDATORY_LABEL *tml=(TOKEN_MANDATORY_LABEL*)tbuf;
    DWORD rid=((SID*)tml->Label.Sid)->SubAuthority[0];
    printf("integrity query status=0x%08lx len=%lu rid=%lu attrs=0x%lx auth=%u\n",
      (unsigned long)st,tret,rid,tml->Label.Attributes,((SID*)tml->Label.Sid)->IdentifierAuthority.Value[5]);
    if(st||tret!=28||rid!=12288||tml->Label.Attributes!=0x60||((SID*)tml->Label.Sid)->IdentifierAuthority.Value[5]!=16) fails++;
    /* raising primary token in use -> c000012b from wineserver */
    {
      char sbuf[64]; TOKEN_MANDATORY_LABEL *sm=(TOKEN_MANDATORY_LABEL*)sbuf;
      SID *ss=(SID*)(sm+1); memset(sbuf,0,sizeof(sbuf));
      ss->Revision=1; ss->SubAuthorityCount=1; ss->IdentifierAuthority.Value[5]=16;
      ss->SubAuthority[0]=16384; sm->Label.Sid=ss; sm->Label.Attributes=0x60;
      st=pST(tok,TokenIntegrityLevel,sbuf,28);
      printf("integrity raise primary status=0x%08lx (expect c000012b)\n",(unsigned long)st);
      if(st!=(NTSTATUS)0xC000012B) fails++;
    }
    HANDLE toksrc=NULL;
    OpenProcessToken(GetCurrentProcess(),TOKEN_DUPLICATE|TOKEN_QUERY,&toksrc);
    HANDLE dup=NULL;
    if(!DuplicateTokenEx(toksrc,TOKEN_QUERY|TOKEN_ADJUST_DEFAULT|TOKEN_ADJUST_PRIVILEGES,NULL,
        SecurityImpersonation,TokenImpersonation,&dup)){printf("dup token failed %lu\n",GetLastError());fails++;}
    else {
      /* enable SeTcbPrivilege for the raise leg */
      TOKEN_PRIVILEGES tp; LUID luid;
      LookupPrivilegeValueA(NULL,"SeTcbPrivilege",&luid);
      tp.PrivilegeCount=1; tp.Privileges[0].Luid=luid; tp.Privileges[0].Attributes=SE_PRIVILEGE_ENABLED;
      BOOL adj=AdjustTokenPrivileges(dup,FALSE,&tp,sizeof(tp),NULL,NULL);
      printf("integrity SeTcb enable ok=%d err=%lu\n",adj,GetLastError());
      DWORD targets[3]={8192,4096,12288};
      for(int i=0;i<3;i++){
        char sbuf[64]; TOKEN_MANDATORY_LABEL *sm=(TOKEN_MANDATORY_LABEL*)sbuf;
        SID *ss=(SID*)(sm+1); memset(sbuf,0,sizeof(sbuf));
        ss->Revision=1; ss->SubAuthorityCount=1; ss->IdentifierAuthority.Value[5]=16;
        ss->SubAuthority[0]=targets[i]; sm->Label.Sid=ss; sm->Label.Attributes=0x60;
        st=pST(dup,TokenIntegrityLevel,sbuf,28);
        tret=0; NTSTATUS qst=pQT(dup,TokenIntegrityLevel,tbuf,sizeof(tbuf),&tret);
        DWORD got=((SID*)((TOKEN_MANDATORY_LABEL*)tbuf)->Label.Sid)->SubAuthority[0];
        printf("integrity set=%lu status=0x%08lx requery rid=%lu qstatus=0x%08lx\n",
          targets[i],(unsigned long)st,got,(unsigned long)qst);
        if(st||qst||got!=targets[i]) fails++;
      }
      /* invalid labels rejected by Rust parser before server */
      {
        char sbuf[64]; TOKEN_MANDATORY_LABEL *sm=(TOKEN_MANDATORY_LABEL*)sbuf;
        SID *ss=(SID*)(sm+1); memset(sbuf,0,sizeof(sbuf));
        ss->Revision=1; ss->SubAuthorityCount=1; ss->IdentifierAuthority.Value[5]=16;
        ss->SubAuthority[0]=9999; sm->Label.Sid=ss; sm->Label.Attributes=0x60;
        st=pST(dup,TokenIntegrityLevel,sbuf,28);
        printf("integrity set unknown rid status=0x%08lx (expect c000000d)\n",(unsigned long)st);
        if(st!=(NTSTATUS)0xC000000D) fails++;
        ss->SubAuthority[0]=8192; ss->IdentifierAuthority.Value[5]=5;
        st=pST(dup,TokenIntegrityLevel,sbuf,28);
        printf("integrity set wrong authority status=0x%08lx (expect c000000d)\n",(unsigned long)st);
        if(st!=(NTSTATUS)0xC000000D) fails++;
      }
      CloseHandle(dup);
    }
    /* no TOKEN_ADJUST_DEFAULT -> denied by wineserver, label unchanged */
    HANDLE dup2=NULL;
    if(!DuplicateTokenEx(toksrc,TOKEN_QUERY,NULL,SecurityImpersonation,TokenImpersonation,&dup2)) fails++;
    else {
      char sbuf[64]; TOKEN_MANDATORY_LABEL *sm=(TOKEN_MANDATORY_LABEL*)sbuf;
      SID *ss=(SID*)(sm+1); memset(sbuf,0,sizeof(sbuf));
      ss->Revision=1; ss->SubAuthorityCount=1; ss->IdentifierAuthority.Value[5]=16;
      ss->SubAuthority[0]=4096; sm->Label.Sid=ss; sm->Label.Attributes=0x60;
      st=pST(dup2,TokenIntegrityLevel,sbuf,28);
      printf("integrity set no-adjust status=0x%08lx (expect c0000022)\n",(unsigned long)st);
      if(st!=(NTSTATUS)0xC0000022) fails++;
      tret=0; st=pQT(dup2,TokenIntegrityLevel,tbuf,sizeof(tbuf),&tret);
      DWORD got=((SID*)((TOKEN_MANDATORY_LABEL*)tbuf)->Label.Sid)->SubAuthority[0];
      printf("integrity after-denied rid=%lu (expect 12288 unchanged)\n",got);
      if(st||got!=12288) fails++;
      CloseHandle(dup2);
    }
    /* repeated dup/set/query/close cycles, handle baseline clean */
    int ifails=0;
    for(int i=0;i<5;i++){
      HANDLE d=NULL;
      if(!DuplicateTokenEx(toksrc,TOKEN_QUERY|TOKEN_ADJUST_DEFAULT,NULL,
          SecurityImpersonation,TokenImpersonation,&d)){ifails++;break;}
      OBJECT_BASIC_INFORMATION bi; ULONG bl=0;
      if(pQ(d,ObjectBasicInformation,&bi,sizeof(bi),&bl)||bi.HandleCount!=1) ifails++;
      char sbuf[64]; TOKEN_MANDATORY_LABEL *sm=(TOKEN_MANDATORY_LABEL*)sbuf;
      SID *ss=(SID*)(sm+1); memset(sbuf,0,sizeof(sbuf));
      ss->Revision=1; ss->SubAuthorityCount=1; ss->IdentifierAuthority.Value[5]=16;
      ss->SubAuthority[0]=8192; sm->Label.Sid=ss; sm->Label.Attributes=0x60;
      if(pST(d,TokenIntegrityLevel,sbuf,28)) ifails++;
      tret=0;
      if(pQT(d,TokenIntegrityLevel,tbuf,sizeof(tbuf),&tret)) ifails++;
      else if(((SID*)((TOKEN_MANDATORY_LABEL*)tbuf)->Label.Sid)->SubAuthority[0]!=8192) ifails++;
      CloseHandle(d);
    }
    printf("checkpoint integrity fails=%d\n",fails); printf("integrity cycles=5 integrity_cycle_fails=%d\n",ifails);
    fails+=ifails;
  }

  /* File SD copy boundary + file-open router allow/deny (5 cycles).
     Prefix drive_c file (unix fs, Wine-synthesized SD, not an NTFS
     volume): copy-in/out only, wineserver owns descriptor, deny
     sourced from wineserver/unix, Rust policy advisory in ntdll. */
  {
    HANDLE f=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ|GENERIC_WRITE|READ_CONTROL|WRITE_DAC,
      FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,CREATE_ALWAYS,0,NULL);
    printf("file create handle=%p err=%lu\n",f,GetLastError());
    if(f==INVALID_HANDLE_VALUE) fails++;
    else {
      char orig[1024], buf[1024]; ULONG olen=0, len=0;
      st=pQSD(f,DACL_SECURITY_INFORMATION,buf,0,&len);
      printf("file qsd short status=0x%08lx len=%lu\n",(unsigned long)st,len);
      if(st!=(NTSTATUS)0xC0000023||!len) fails++;
      st=pQSD(f,DACL_SECURITY_INFORMATION,orig,sizeof(orig),&olen);
      SECURITY_DESCRIPTOR_RELATIVE *osd=(void*)orig;
      printf("file qsd status=0x%08lx len=%lu rev=%d ctrl=0x%04x dacl_off=%lu\n",
        (unsigned long)st,olen,osd->Revision,osd->Control,(unsigned long)osd->Dacl);
      if(st||osd->Revision!=1||!osd->Dacl) fails++;
      st=pSSD(f,DACL_SECURITY_INFORMATION,orig);
      printf("file ssd same status=0x%08lx\n",(unsigned long)st);
      if(st) fails++;
      /* invalid SD rejected at copy boundary, stored SD unchanged */
      char bad[64]; memset(bad,0xFF,sizeof(bad));
      st=pSSD(f,DACL_SECURITY_INFORMATION,bad);
      printf("file ssd invalid status=0x%08lx (expect c0000079)\n",(unsigned long)st);
      if(st!=(NTSTATUS)0xC0000079) fails++;
      len=0; st=pQSD(f,DACL_SECURITY_INFORMATION,buf,sizeof(buf),&len);
      int same=(len==olen&&!memcmp(buf,orig,olen));
      printf("file qsd after-invalid status=0x%08lx len=%lu same=%d\n",(unsigned long)st,len,same);
      if(st||!same) fails++;
      /* no WRITE_DAC -> deny from wineserver */
      HANDLE r=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
      if(r==INVALID_HANDLE_VALUE) fails++;
      else { st=pSSD(r,DACL_SECURITY_INFORMATION,orig);
        printf("file ssd no-write-dac status=0x%08lx (expect c0000022)\n",(unsigned long)st);
        if(st!=(NTSTATUS)0xC0000022) fails++; CloseHandle(r); }
      /* deny Everyone write, allow full: Wine maps to effective masks */
      char dbuf[256]; memset(dbuf,0,sizeof(dbuf));
      SECURITY_DESCRIPTOR_RELATIVE *dsd=(void*)dbuf;
      dsd->Revision=1; dsd->Control=SE_SELF_RELATIVE|SE_DACL_PRESENT; dsd->Dacl=20;
      ACL *acl=(ACL*)(dbuf+20); acl->AclRevision=2; acl->AceCount=2;
      int asz=8;
      for(int i=0;i<2;i++){ BYTE *p=(BYTE*)acl+asz; ACE_HEADER *h=(void*)p;
        h->AceType=i==0?ACCESS_DENIED_ACE_TYPE:ACCESS_ALLOWED_ACE_TYPE; h->AceFlags=0; h->AceSize=20;
        *(DWORD*)(p+4)=i==0?FILE_WRITE_DATA:0x001f01ff;
        SID *sid=(SID*)(p+8); memset(sid,0,12); sid->Revision=1; sid->SubAuthorityCount=1;
        sid->IdentifierAuthority.Value[5]=1; sid->SubAuthority[0]=0; asz+=20; }
      acl->AclSize=asz;
      st=pSSD(f,DACL_SECURITY_INFORMATION,dbuf);
      printf("file ssd deny-write status=0x%08lx\n",(unsigned long)st);
      if(st) fails++;
      CloseHandle(f);
      HANDLE w=CreateFileA("C:\\NKTestFile.txt",GENERIC_WRITE,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
      printf("file open write-denied handle=%p err=%lu (expect err=5)\n",w,GetLastError());
      if(w!=INVALID_HANDLE_VALUE){fails++;CloseHandle(w);}
      else if(GetLastError()!=5) fails++;
      r=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
      printf("file open read-allowed handle=%p err=%lu\n",r,GetLastError());
      if(r==INVALID_HANDLE_VALUE) fails++; else CloseHandle(r);
      /* restore original SD, write allowed again */
      f=CreateFileA("C:\\NKTestFile.txt",READ_CONTROL|WRITE_DAC,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
      if(f==INVALID_HANDLE_VALUE) fails++;
      else { st=pSSD(f,DACL_SECURITY_INFORMATION,orig);
        printf("file ssd restore status=0x%08lx\n",(unsigned long)st); if(st) fails++; CloseHandle(f); }
      w=CreateFileA("C:\\NKTestFile.txt",GENERIC_WRITE,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
      printf("file open write-restored handle=%p err=%lu\n",w,GetLastError());
      if(w==INVALID_HANDLE_VALUE) fails++; else CloseHandle(w);
      /* 5 cycles open/query/set-same/close, handle baseline 1 */
      int ffails=0;
      for(int i=0;i<5;i++){
        HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ|READ_CONTROL|WRITE_DAC,
          FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
        if(h==INVALID_HANDLE_VALUE){ffails++;break;}
        OBJECT_BASIC_INFORMATION bi; ULONG bl=0;
        if(pQ(h,ObjectBasicInformation,&bi,sizeof(bi),&bl)||bi.HandleCount!=1) ffails++;
        ULONG l2=0; if(pQSD(h,DACL_SECURITY_INFORMATION,buf,sizeof(buf),&l2)) ffails++;
        if(pSSD(h,DACL_SECURITY_INFORMATION,buf)) ffails++;
        CloseHandle(h);
      }
      printf("checkpoint file fails=%d\n",fails); printf("file cycles=5 file_cycle_fails=%d\n",ffails);
      fails+=ffails;
    }
    /* NTsync wiring check (probe leg): event/mutex sync works;
       host /dev/ntsync presence recorded in proof doc. */
    HANDLE ev2=CreateEventA(NULL,FALSE,FALSE,NULL);
    HANDLE mu=CreateMutexA(NULL,FALSE,NULL);
    DWORD wr=WaitForSingleObject(mu,1000);
    int sync_ok=ev2&&mu&&wr==WAIT_OBJECT_0;
    if(mu&&wr==WAIT_OBJECT_0) ReleaseMutex(mu);
    if(ev2){SetEvent(ev2); sync_ok=sync_ok&&WaitForSingleObject(ev2,1000)==WAIT_OBJECT_0;}
    printf("sync event/mutex ok=%d\n",sync_ok);
    if(!sync_ok) fails++;
    if(ev2)CloseHandle(ev2); if(mu)CloseHandle(mu);
  }
  /* Real NTFS image SD leg: SD bytes extracted from a mkfs.ntfs image
     (libntfs-3g ntfssecaudit, security key 0x103, owner S-1-5-32-544,
     DACL deny Everyone FILE_WRITE_DATA / allow Everyone read / allow
     Administrators full). Loop mount unavailable in container (no
     /dev/fuse, no ntfs3), so Wine applies the NTFS-stored SD to the
     prefix file; deny must still come from wineserver/unix and the
     Rust policy router must log decision 0 write / 1 read. */
  {
    char ntsd[512]; DWORD nread=0;
    HANDLE sf=CreateFileA("C:\\NKNTFSSD.bin",GENERIC_READ,FILE_SHARE_READ,NULL,OPEN_EXISTING,0,NULL);
    if(sf==INVALID_HANDLE_VALUE){printf("ntfs sd file missing err=%lu\n",GetLastError());fails++;}
    else {
      ReadFile(sf,ntsd,sizeof(ntsd),&nread,NULL); CloseHandle(sf);
      printf("ntfs sd bytes=%lu rev=%d ctrl=0x%04x\n",nread,ntsd[0],
        ((SECURITY_DESCRIPTOR_RELATIVE*)ntsd)->Control);
      if(nread!=124) fails++;
      /* Verify the NTFS-stored source SD itself before applying it. */
      { SECURITY_DESCRIPTOR_RELATIVE *nsd=(void*)ntsd;
        ACL *na=nsd->Dacl?(ACL*)(ntsd+nsd->Dacl):NULL;
        int sdeny=0,sread=0,sadmin=0;
        if(na){ BYTE *p=(BYTE*)na+8;
          for(int i=0;i<na->AceCount;i++){ ACE_HEADER *h=(void*)p;
            DWORD mask=*(DWORD*)(p+4); SID *sid=(SID*)(p+8);
            printf("ntfs src ace%d type=%d mask=0x%lx sid_auth=%d sub0=%lu\n",i,h->AceType,mask,
              sid->IdentifierAuthority.Value[5],sid->SubAuthority[0]);
            if(h->AceType==ACCESS_DENIED_ACE_TYPE&&mask==FILE_WRITE_DATA&&
               sid->IdentifierAuthority.Value[5]==1&&sid->SubAuthority[0]==0) sdeny=1;
            if(h->AceType==ACCESS_ALLOWED_ACE_TYPE&&mask==0x00120089&&
               sid->IdentifierAuthority.Value[5]==1&&sid->SubAuthority[0]==0) sread=1;
            if(h->AceType==ACCESS_ALLOWED_ACE_TYPE&&mask==0x001f01ff&&
               sid->IdentifierAuthority.Value[5]==5&&sid->SubAuthority[0]==32) sadmin=1;
            p+=h->AceSize; } }
        printf("ntfs src aces=%d deny=%d allowread=%d allowadmin=%d\n",
          na?na->AceCount:-1,sdeny,sread,sadmin);
        if(!na||na->AceCount!=3||!sdeny||!sread||!sadmin) fails++;
      }
      char orig[1024]; ULONG olen=0;
      HANDLE f=CreateFileA("C:\\NKTestFile.txt",READ_CONTROL|WRITE_DAC,
        FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
      if(f==INVALID_HANDLE_VALUE) fails++;
      else {
        st=pQSD(f,DACL_SECURITY_INFORMATION,orig,sizeof(orig),&olen);
        if(st) fails++;
        st=pSSD(f,DACL_SECURITY_INFORMATION,ntsd);
        printf("ntfs ssd status=0x%08lx\n",(unsigned long)st);
        if(st) fails++;
        char qb[1024]; ULONG qlen=0;
        st=pQSD(f,DACL_SECURITY_INFORMATION,qb,sizeof(qb),&qlen);
        SECURITY_DESCRIPTOR_RELATIVE *qsd=(void*)qb;
        ACL *qa=qsd->Dacl?(ACL*)(qb+qsd->Dacl):NULL;
        /* Wine on unix fs folds the deny ACE into effective granted
           masks on query (no deny ACE returned): Everyone keeps read
           bits without FILE_WRITE_DATA, SYSTEM keeps full. The raw
           NTFS DACL fidelity is asserted on the source SD above and
           by the live write-deny/read-allow opens below. */
        int effread=0,effsystem=0;
        if(qa){ BYTE *p=(BYTE*)qa+8;
          for(int i=0;i<qa->AceCount;i++){ ACE_HEADER *h=(void*)p;
            DWORD mask=*(DWORD*)(p+4); SID *sid=(SID*)(p+8);
            printf("ntfs ace%d type=%d mask=0x%lx sid_auth=%d sub0=%lu\n",i,h->AceType,mask,
              sid->IdentifierAuthority.Value[5],sid->SubAuthority[0]);
            if(h->AceType==ACCESS_ALLOWED_ACE_TYPE&&
               sid->IdentifierAuthority.Value[5]==1&&sid->SubAuthority[0]==0&&
               (mask&FILE_READ_DATA)&&!(mask&FILE_WRITE_DATA)) effread=1;
            if(h->AceType==ACCESS_ALLOWED_ACE_TYPE&&mask==0x001f01ff&&
               sid->IdentifierAuthority.Value[5]==5&&sid->SubAuthority[0]==18) effsystem=1;
            p+=h->AceSize; } }
        printf("ntfs qsd status=0x%08lx len=%lu aces=%d effread_nowrite=%d effsystem=%d\n",
          (unsigned long)st,qlen,qa?qa->AceCount:-1,effread,effsystem);
        if(st||!effread||!effsystem) fails++;
        CloseHandle(f);
        HANDLE w=CreateFileA("C:\\NKTestFile.txt",GENERIC_WRITE,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
        printf("ntfs open write-denied handle=%p err=%lu (expect err=5)\n",w,GetLastError());
        if(w!=INVALID_HANDLE_VALUE){fails++;CloseHandle(w);}
        else if(GetLastError()!=5) fails++;
        HANDLE r=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
        printf("ntfs open read-allowed handle=%p err=%lu\n",r,GetLastError());
        if(r==INVALID_HANDLE_VALUE) fails++;
        else { st=pSSD(r,DACL_SECURITY_INFORMATION,ntsd);
          printf("ntfs ssd no-write-dac status=0x%08lx (expect c0000022)\n",(unsigned long)st);
          if(st!=(NTSTATUS)0xC0000022) fails++; CloseHandle(r); }
        /* 5 cycles set NTFS SD / query / close, handle baseline 1 */
        int nfails=0;
        for(int i=0;i<5;i++){
          HANDLE h=CreateFileA("C:\\NKTestFile.txt",READ_CONTROL|WRITE_DAC,
            FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
          if(h==INVALID_HANDLE_VALUE){nfails++;break;}
          OBJECT_BASIC_INFORMATION bi; ULONG bl=0;
          if(pQ(h,ObjectBasicInformation,&bi,sizeof(bi),&bl)||bi.HandleCount!=1) nfails++;
          if(pSSD(h,DACL_SECURITY_INFORMATION,ntsd)) nfails++;
          ULONG l2=0; if(pQSD(h,DACL_SECURITY_INFORMATION,qb,sizeof(qb),&l2)) nfails++;
          CloseHandle(h);
        }
        printf("checkpoint ntfs fails=%d\n",fails); printf("ntfs cycles=5 ntfs_cycle_fails=%d\n",nfails);
        fails+=nfails;
        /* restore original SD, write allowed again */
        f=CreateFileA("C:\\NKTestFile.txt",READ_CONTROL|WRITE_DAC,
          FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
        if(f==INVALID_HANDLE_VALUE) fails++;
        else { st=pSSD(f,DACL_SECURITY_INFORMATION,orig);
          printf("ntfs ssd restore status=0x%08lx\n",(unsigned long)st);
          if(st) fails++; CloseHandle(f); }
        w=CreateFileA("C:\\NKTestFile.txt",GENERIC_WRITE,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
        printf("ntfs open write-restored handle=%p err=%lu\n",w,GetLastError());
        if(w==INVALID_HANDLE_VALUE) fails++; else CloseHandle(w);
      }
    }
  }
  /* Option C: Unicorn hybrid hand-off, allowlisted IOCTL 0x222000.
     Native -> ntdll trap -> wineserver handle validation -> Rust
     Unicorn slice (context save/restore, stub import) -> status +
     buffer written back -> native resumes. Stateless. */
  {
    int sfails=0;
    for(int i=0;i<5;i++){
      HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
      if(h==INVALID_HANDLE_VALUE){sfails++;break;}
      if(pQ(h,ObjectBasicInformation,&info,sizeof(info),&len)||info.HandleCount!=1) sfails++;
      DWORD input=42+(DWORD)i; unsigned __int64 output=0;
      struct { NTSTATUS Status; ULONG_PTR Information; } iosb; memset(&iosb,0,sizeof(iosb));
      st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222000,&input,sizeof(input),&output,sizeof(output));
      printf("slice ioctl cycle=%d status=0x%08lx info=%Iu output=%I64u expect=%lu\n",
        i,(unsigned long)st,(size_t)iosb.Information,output,1000UL+42UL+(ULONG)i);
      if(st||iosb.Status||iosb.Information!=8||output!=1000+42+(unsigned)i) sfails++;
      /* non-allowlisted code: untouched Wine path, must not succeed via slice */
      memset(&iosb,0,sizeof(iosb)); output=0;
      st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222004,&input,sizeof(input),&output,sizeof(output));
      printf("slice ioctl non-allowlist status=0x%08lx output=%I64u\n",(unsigned long)st,output);
      if(!st||output) sfails++;
      CloseHandle(h);
    }
    /* bogus handle: wineserver validation denies before slice */
    {
      DWORD input=42; unsigned __int64 output=0;
      struct { NTSTATUS Status; ULONG_PTR Information; } iosb; memset(&iosb,0,sizeof(iosb));
      st=pIOCTL((HANDLE)(ULONG_PTR)0x1234,NULL,NULL,NULL,&iosb,0x00222000,&input,sizeof(input),&output,sizeof(output));
      printf("slice ioctl bogus-handle status=0x%08lx output=%I64u\n",(unsigned long)st,output);
      if(!st||output) sfails++;
    }
    printf("checkpoint slice fails=%d\n",fails); printf("slice cycles=5 slice_cycle_fails=%d\n",sfails);
    fails+=sfails;
  }
  /* Hardened slice contract + first stateful slice: IOCTL 0x222008
     counter snapshot/restore across calls (input 42 + stub 1000 +
     counter 0..4), fault injection (writes output, bumps counter,
     jumps unmapped) must give explicit status, untouched buffer,
     info=0, and no state commit; short output explicit
     BUFFER_TOO_SMALL with required length. */
  {
    int sfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) sfails++;
    else {
      for(int i=0;i<5;i++){
        DWORD input=42; unsigned __int64 output=0;
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222008,&input,sizeof(input),&output,sizeof(output));
        printf("slice stateful cycle=%d status=0x%08lx info=%Iu output=%I64u expect=%lu\n",
          i,(unsigned long)st,(size_t)iosb.Information,output,1042UL+(ULONG)i);
        if(st||iosb.Information!=8||output!=1042+(unsigned)i) sfails++;
      }
      /* fault injection: no partial write-back, no state commit */
      {
        DWORD input=0xDEADF00D; unsigned __int64 output=0xA5A5A5A5A5A5A5A5ULL;
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222008,&input,sizeof(input),&output,sizeof(output));
        printf("slice fault-inject status=0x%08lx info=%Iu output=%I64x\n",
          (unsigned long)st,(size_t)iosb.Information,output);
        if(st!=(NTSTATUS)0xc00000bb||iosb.Information!=0||output!=0xA5A5A5A5A5A5A5A5ULL) sfails++;
      }
      /* counter must be 5 (fault bump not committed): output 1047 */
      {
        DWORD input=42; unsigned __int64 output=0;
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222008,&input,sizeof(input),&output,sizeof(output));
        printf("slice stateful after-fault status=0x%08lx output=%I64u expect=1047\n",
          (unsigned long)st,output);
        if(st||output!=1047) sfails++;
      }
      /* short output: BUFFER_TOO_SMALL, required len, untouched */
      {
        DWORD input=42; DWORD output=0xA5A5A5A5;
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222008,&input,sizeof(input),&output,sizeof(output));
        printf("slice short-out status=0x%08lx info=%Iu output=%08lx\n",
          (unsigned long)st,(size_t)iosb.Information,output);
        if(st!=(NTSTATUS)0xc0000023||iosb.Information!=8||output!=0xA5A5A5A5) sfails++;
      }
      if(pQ(h,ObjectBasicInformation,&info,sizeof(info),&len)||info.HandleCount!=1) sfails++;
      CloseHandle(h);
    }
    printf("slice stateful cycles=5 slice_stateful_fails=%d\n",sfails);
    fails+=sfails;
  }
  /* Donor batch live: tieline-style capability grant + wstrace-style
     bounded trace bus via allowlisted IOCTLs 0x222010/0x222018.
     Wineserver validates handle first; Rust grant/trace state only. */
  {
    int dfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) dfails++;
    else {
      unsigned __int64 lastseq=0;
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        DWORD ev=0xD000+(DWORD)i; unsigned __int64 out=0;
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222010,&ev,sizeof(ev),&out,sizeof(out));
        if(st||iosb.Information!=8||(out&0xffffffffULL)<=lastseq) dfails++;
        lastseq=out&0xffffffffULL;
        DWORD issue[5]={0,4242,0x3,1000+(DWORD)i,100}; unsigned __int64 id=0;
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222018,issue,sizeof(issue),&id,sizeof(id));
        if(st||!id) dfails++;
        DWORD chk[6]={1,4242,0x1,1000+(DWORD)i,0,(DWORD)id}; unsigned __int64 ok=0;
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222018,chk,sizeof(chk),&ok,sizeof(ok));
        if(st||ok!=1) dfails++;
        chk[1]=9999; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222018,chk,sizeof(chk),&ok,sizeof(ok));
        if(st!=(NTSTATUS)0xC0000022) dfails++;
        chk[1]=4242; chk[3]=2000+(DWORD)i; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222018,chk,sizeof(chk),&ok,sizeof(ok));
        if(st!=(NTSTATUS)0xC0000022) dfails++;
        printf("donor cycle=%d seq=%I64u grant=%I64u dfails=%d\n",i,lastseq,id,dfails);
      }
      DWORD ev=0xD100; unsigned __int64 out=0;
      struct { NTSTATUS Status; ULONG_PTR Information; } iosb; memset(&iosb,0,sizeof(iosb));
      st=pIOCTL((HANDLE)(ULONG_PTR)0x1234,NULL,NULL,NULL,&iosb,0x00222010,&ev,sizeof(ev),&out,sizeof(out));
      if(st!=(NTSTATUS)0xC0000008||out) dfails++;
      CloseHandle(h);
    }
    printf("checkpoint donor fails=%d\n",fails); printf("donor cycles=5 donor_fails=%d\n",dfails);
    fails+=dfails;
  }
  /* donor_kernel SUD dispatch live: register/dispatch/duplicate/
     unknown-deny, 5 cycles. */
  {
    int ufails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) ufails++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        DWORD nr=0x9000+(DWORD)i, cls=1+((DWORD)i%4);
        DWORD reg[3]={0,nr,cls}; unsigned __int64 out=0;
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222020,reg,sizeof(reg),&out,sizeof(out));
        if(st||out!=cls) ufails++;
        DWORD dsp[3]={1,nr,cls}; out=0; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222020,dsp,sizeof(dsp),&out,sizeof(out));
        if(st||out!=cls) ufails++;
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222020,reg,sizeof(reg),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC0000022) ufails++;
        DWORD unk[3]={1,0xDEAD,1}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222020,unk,sizeof(unk),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC00000BB) ufails++;
        printf("sud cycle=%d nr=0x%lx class=%lu ufails=%d\n",i,nr,cls,ufails);
      }
      CloseHandle(h);
    }
    printf("checkpoint sud fails=%d\n",fails); printf("sud cycles=5 sud_fails=%d\n",ufails);
    fails+=ufails;
  }
  /* donor_shell gate live: loopback ok, LAN/default-cred refused. */
  {
    int gfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) gfails++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        DWORD ok[5]={1,0,2,4096,(DWORD)i%3}; unsigned __int64 out=0;
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222028,ok,sizeof(ok),&out,sizeof(out));
        if(st||out!=1) gfails++;
        DWORD lan[5]={0,0,2,4096,0}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222028,lan,sizeof(lan),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC0000022) gfails++;
        DWORD cred[5]={1,1,2,4096,0}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222028,cred,sizeof(cred),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC0000022) gfails++;
        printf("shellgate cycle=%d gfails=%d\n",i,gfails);
      }
      CloseHandle(h);
    }
    printf("checkpoint shellgate fails=%d\n",fails); printf("shellgate cycles=5 shellgate_fails=%d\n",gfails);
    fails+=gfails;
  }
  /* donor_compat gate live: sync backends + dxvk/vkd3d packing. */
  {
    int cf2=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) cf2++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        DWORD cfg[4]={(DWORD)(i%4),1,1,1}; unsigned __int64 out=0;
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222030,cfg,sizeof(cfg),&out,sizeof(out));
        if(st||(out&0xff)!=(unsigned)(i%4)) cf2++;
        DWORD bad[4]={3,1,0,0}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222030,bad,sizeof(bad),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC00000BB) cf2++;
        printf("compat cycle=%d sync=%d cfails=%d\n",i,i%4,cf2);
      }
      CloseHandle(h);
    }
    printf("checkpoint compat fails=%d\n",fails); printf("compat cycles=5 compat_fails=%d\n",cf2);
    fails+=cf2;
  }
  /* donor_checkpoint live: freeze/dump/restore, gpu refused. */
  {
    int kfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) kfails++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        unsigned __int64 out=0;
        DWORD gpu[2]={0,1}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222038,gpu,sizeof(gpu),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC00000BB) kfails++;
        DWORD ops[3][2]={{0,0},{1,0},{2,0}};
        for(int k=0;k<3;k++){ memset(&iosb,0,sizeof(iosb));
          st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222038,ops[k],sizeof(ops[k]),&out,sizeof(out));
          if(st) kfails++; }
        printf("ckpt cycle=%d kfails=%d\n",i,kfails);
      }
      CloseHandle(h);
    }
    printf("checkpoint ckpt fails=%d\n",fails); printf("ckpt cycles=5 ckpt_fails=%d\n",kfails);
    fails+=kfails;
  }
  /* linux_boss gate live. */
  {
    int bfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) bfails++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        unsigned __int64 out=0; DWORD ok[4]={1,1,1,0};
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222040,ok,sizeof(ok),&out,sizeof(out));
        if(st||out!=1) bfails++;
        DWORD vm[4]={1,1,1,1}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222040,vm,sizeof(vm),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC0000022) bfails++;
        printf("boss cycle=%d bfails=%d\n",i,bfails);
      }
      CloseHandle(h);
    }
    printf("checkpoint boss fails=%d\n",fails); printf("boss cycles=5 boss_fails=%d\n",bfails);
    fails+=bfails;
  }
  /* registry gate live: unbound profile refused. */
  {
    int rfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) rfails++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        unsigned __int64 out=0; DWORD nk[3]={0,0,0};
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222048,nk,sizeof(nk),&out,sizeof(out));
        if(st||out!=1) rfails++;
        DWORD prof[3]={0,0,1}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222048,prof,sizeof(prof),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC0000022) rfails++;
        DWORD bound[3]={1,(DWORD)i+1,2}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222048,bound,sizeof(bound),&out,sizeof(out));
        if(st) rfails++;
        printf("reggate cycle=%d rfails=%d\n",i,rfails);
      }
      CloseHandle(h);
    }
    printf("checkpoint reggate fails=%d\n",fails); printf("reggate cycles=5 reggate_fails=%d\n",rfails);
    fails+=rfails;
  }
  /* arm router gate live. */
  {
    int afails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) afails++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        unsigned __int64 out=0; DWORD q[3]={1,1,0};
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222050,q,sizeof(q),&out,sizeof(out));
        if(st||out!=1) afails++;
        DWORD sl[3]={0x1000,5,0}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222050,sl,sizeof(sl),&out,sizeof(out));
        if(st||out!=2) afails++;
        DWORD no[3]={999,1,0}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222050,no,sizeof(no),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC00000BB) afails++;
        printf("arm cycle=%d afails=%d\n",i,afails);
      }
      CloseHandle(h);
    }
    printf("checkpoint arm fails=%d\n",fails); printf("arm cycles=5 arm_fails=%d\n",afails);
    fails+=afails;
  }
  /* token gate live. */
  {
    int tfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) tfails++;
    else {
      DWORD rids[5]={4096,8192,12288,16384,8192};
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        unsigned __int64 out=0; DWORD tok[4]={1,rids[i],8,21};
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222058,tok,sizeof(tok),&out,sizeof(out));
        if(st||out!=rids[i]) tfails++;
        DWORD s0[4]={0,rids[i],8,21}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222058,s0,sizeof(s0),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC0000022) tfails++;
        printf("tokengate cycle=%d rid=%lu tfails=%d\n",i,rids[i],tfails);
      }
      CloseHandle(h);
    }
    printf("checkpoint tokengate fails=%d\n",fails); printf("tokengate cycles=5 tokengate_fails=%d\n",tfails);
    fails+=tfails;
  }
  /* sync gate live. */
  {
    int yfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) yfails++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        unsigned __int64 out=0; DWORD any[3]={0,5,4};
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222060,any,sizeof(any),&out,sizeof(out));
        if(st||out!=2) yfails++;
        DWORD all[3]={1,5,4}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222060,all,sizeof(all),&out,sizeof(out));
        if(st||out!=0xffffffffULL) yfails++;
        printf("syncgate cycle=%d yfails=%d\n",i,yfails);
      }
      CloseHandle(h);
    }
    printf("checkpoint syncgate fails=%d\n",fails); printf("syncgate cycles=5 syncgate_fails=%d\n",yfails);
    fails+=yfails;
  }
  /* profile gate live. */
  {
    int pfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) pfails++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        unsigned __int64 out=0; DWORD bound[3]={1,1,0};
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222068,bound,sizeof(bound),&out,sizeof(out));
        if(st||out!=1) pfails++;
        DWORD unb[3]={0,0,0}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222068,unb,sizeof(unb),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC0000022) pfails++;
        printf("profilegate cycle=%d pfails=%d\n",i,pfails);
      }
      CloseHandle(h);
    }
    printf("checkpoint profilegate fails=%d\n",fails); printf("profilegate cycles=5 profilegate_fails=%d\n",pfails);
    fails+=pfails;
  }
  /* NekoNT QPC gate live (GPL-3.0 qpc_math.h port): publish/value,
     counter never backwards across 5 republish cycles. */
  {
    int nfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) nfails++;
    else {
      unsigned __int64 rate=(unsigned __int64)(((__int128)1<<64)/300), last=0;
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        unsigned __int64 out=0, base=0;
        unsigned __int64 pub[4]={0,10000000ULL+i*3000000ULL,50000000ULL+i*10000ULL,rate};
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222070,pub,sizeof(pub),&base,sizeof(base));
        if(st||base<last) nfails++;
        unsigned __int64 val[4]={1,pub[1]+300000ULL,pub[2]+1000ULL,0};
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222070,val,sizeof(val),&out,sizeof(out));
        if(st||out<base||out-base>1001) nfails++;
        last=out;
        printf("nekogate cycle=%d base=%llu v=%llu nfails=%d\n",i,base,out,nfails);
      }
      CloseHandle(h);
    }
    printf("checkpoint nekogate fails=%d\n",fails); printf("nekogate cycles=5 nekogate_fails=%d\n",nfails);
    fails+=nfails;
  }
  /* finished donor gates live: input/graphics/file/access/session/pe/oracle */
  {
    int dfails=0;
    HANDLE h=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(h==INVALID_HANDLE_VALUE) dfails++;
    else {
      for(int i=0;i<5;i++){
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb;
        unsigned __int64 out=0;
        DWORD inp[3]={3,96,192}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222078,inp,sizeof(inp),&out,sizeof(out));
        if(st||out!=0x100) dfails++;
        DWORD gfx[2]={3,0}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222080,gfx,sizeof(gfx),&out,sizeof(out));
        if(st||!out) dfails++;
        DWORD fil[4]={1,1,1,1}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222088,fil,sizeof(fil),&out,sizeof(out));
        if(st||out!=1) dfails++;
        DWORD filb[4]={2,0,1,1}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222088,filb,sizeof(filb),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC0000022) dfails++;
        DWORD acc[2]={16384,8192}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222090,acc,sizeof(acc),&out,sizeof(out));
        if(st||out!=1) dfails++;
        char nm[9]; DWORD nl=5; memcpy(nm,&nl,4); memcpy(nm+4,"NKObj",5);
        memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x00222098,nm,sizeof(nm),&out,sizeof(out));
        if(st||out!=1) dfails++;
        DWORD ora[2]={0,1}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x002220a8,ora,sizeof(ora),&out,sizeof(out));
        if(st||out!=1) dfails++;
        DWORD orab[2]={0,3}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x002220a8,orab,sizeof(orab),&out,sizeof(out));
        if(st!=(NTSTATUS)0xC0000022) dfails++;
        /* kernel seam one entity + all donor groups meet here */
        DWORD ks[2]={0,0}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x002220b0,ks,sizeof(ks),&out,sizeof(out));
        if(st||out!=255) dfails++;
        DWORD kd[2]={1,0x10}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x002220b0,kd,sizeof(kd),&out,sizeof(out));
        if(st||out!=1) dfails++;
        DWORD ku[2]={1,0xbad}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x002220b0,ku,sizeof(ku),&out,sizeof(out));
        if(st||out!=4) dfails++;
        DWORD kg[2]={2,0}; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(h,NULL,NULL,NULL,&iosb,0x002220b0,kg,sizeof(kg),&out,sizeof(out));
        if(st||out!=63) dfails++;
        printf("donorgate cycle=%d dfails=%d\n",i,dfails);
      }
      CloseHandle(h);
    }
    printf("checkpoint donorgate fails=%d\n",fails); printf("donorgate cycles=5 donorgate_fails=%d\n",dfails);
    fails+=dfails;
  }
  /* Combined end-to-end authority probe: session + TokenIntegrityLevel
     + file SD/access router + registry + Unicorn slice interleaved in
     each of 5 cycles under one handle/authority contract. Wineserver
     owns every handle, access check, descriptor and final deny; Rust
     adapter/slice supply validation, label format, advisory policy and
     foreign-routine execution only. Cross-module checks: a deny in one
     module must leave the other modules' state unchanged, and every
     handle returns to baseline 1 each cycle (no authority leak). */
  {
    int cfails=0;
    /* capture file original SD once (prior legs restored it) */
    char corig[1024]; ULONG colen=0;
    HANDLE cf=CreateFileA("C:\\NKTestFile.txt",READ_CONTROL|WRITE_DAC,
      FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
    if(cf==INVALID_HANDLE_VALUE) cfails++;
    else { if(pQSD(cf,DACL_SECURITY_INFORMATION,corig,sizeof(corig),&colen)) cfails++;
           CloseHandle(cf); }
    DWORD rids[5]={8192,4096,12288,8192,4096};
    for(int i=0;i<5;i++){
      /* 1. session: set TokenSessionId=10+i, open that session dir,
            restore 1; malformed id rejected; no-adjust deny leaves
            session at 1 (wineserver-sourced). */
      DWORD want_sid=10+(DWORD)i, got_sid=0xFFFFFFFF, sret=0;
      st=pST(tok,TokenSessionId,&want_sid,sizeof(want_sid));
      if(st) cfails++;
      st=pQT(tok,TokenSessionId,&got_sid,sizeof(got_sid),&sret);
      if(st||got_sid!=want_sid) cfails++;
      WCHAR dpath[64]; wsprintfW(dpath,L"\\Sessions\\%lu\\BaseNamedObjects",want_sid);
      UNICODE_STRING dn; OBJECT_ATTRIBUTES oa; HANDLE dir=NULL;
      RtlInitUnicodeString(&dn,dpath);
      InitializeObjectAttributes(&oa,&dn,0,NULL,NULL);
      st=pOD(&dir,DIRECTORY_QUERY,&oa);
      if(st||!dir) cfails++;
      if(dir){ char nb[512]; ULONG nl=0;
        if(pQ(dir,ObjectNameInformation,nb,sizeof(nb),&nl)) cfails++;
        else if(!wcsstr(((OBJECT_NAME_INFORMATION*)nb)->Name.Buffer,L"BaseNamedObjects")) cfails++;
        OBJECT_BASIC_INFORMATION bi; ULONG bl=0;
        if(pQ(dir,ObjectBasicInformation,&bi,sizeof(bi),&bl)||bi.HandleCount!=1) cfails++;
        CloseHandle(dir); }
      DWORD one=1; st=pST(tok,TokenSessionId,&one,sizeof(one));
      got_sid=0xFFFFFFFF; NTSTATUS qst=pQT(tok,TokenSessionId,&got_sid,sizeof(got_sid),&sret);
      if(st||qst||got_sid!=1) cfails++;
      HANDLE tokro=NULL; OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY,&tokro);
      DWORD seven=7; st=pST(tokro,TokenSessionId,&seven,sizeof(seven));
      if(st!=(NTSTATUS)0xC0000022) cfails++;
      got_sid=0xFFFFFFFF; qst=pQT(tok,TokenSessionId,&got_sid,sizeof(got_sid),&sret);
      if(qst||got_sid!=1) cfails++; /* deny left session unchanged */
      if(tokro) CloseHandle(tokro);
      /* 2. integrity: dup token set/query rid cycle value; no-adjust
            dup denied by wineserver, label unchanged. */
      HANDLE toksrc2=NULL, dup=NULL, dupro=NULL;
      OpenProcessToken(GetCurrentProcess(),TOKEN_DUPLICATE|TOKEN_QUERY,&toksrc2);
      if(!DuplicateTokenEx(toksrc2,TOKEN_QUERY|TOKEN_ADJUST_DEFAULT|TOKEN_ADJUST_PRIVILEGES,
          NULL,SecurityImpersonation,TokenImpersonation,&dup)) cfails++;
      else {
        TOKEN_PRIVILEGES tp; LUID luid;
        LookupPrivilegeValueA(NULL,"SeTcbPrivilege",&luid);
        tp.PrivilegeCount=1; tp.Privileges[0].Luid=luid;
        tp.Privileges[0].Attributes=SE_PRIVILEGE_ENABLED;
        AdjustTokenPrivileges(dup,FALSE,&tp,sizeof(tp),NULL,NULL);
        char sbuf[64]; TOKEN_MANDATORY_LABEL *sm=(TOKEN_MANDATORY_LABEL*)sbuf;
        SID *ss=(SID*)(sm+1); memset(sbuf,0,sizeof(sbuf));
        ss->Revision=1; ss->SubAuthorityCount=1; ss->IdentifierAuthority.Value[5]=16;
        ss->SubAuthority[0]=rids[i]; sm->Label.Sid=ss; sm->Label.Attributes=0x60;
        st=pST(dup,TokenIntegrityLevel,sbuf,28);
        char tbuf[64]; ULONG tret=0;
        qst=pQT(dup,TokenIntegrityLevel,tbuf,sizeof(tbuf),&tret);
        DWORD got_rid=((SID*)((TOKEN_MANDATORY_LABEL*)tbuf)->Label.Sid)->SubAuthority[0];
        if(st||qst||tret!=28||got_rid!=rids[i]) cfails++;
        OBJECT_BASIC_INFORMATION bi; ULONG bl=0;
        if(pQ(dup,ObjectBasicInformation,&bi,sizeof(bi),&bl)||bi.HandleCount!=1) cfails++;
        CloseHandle(dup);
      }
      if(!DuplicateTokenEx(toksrc2,TOKEN_QUERY,NULL,SecurityImpersonation,
          TokenImpersonation,&dupro)) cfails++;
      else {
        char sbuf[64]; TOKEN_MANDATORY_LABEL *sm=(TOKEN_MANDATORY_LABEL*)sbuf;
        SID *ss=(SID*)(sm+1); memset(sbuf,0,sizeof(sbuf));
        ss->Revision=1; ss->SubAuthorityCount=1; ss->IdentifierAuthority.Value[5]=16;
        ss->SubAuthority[0]=4096; sm->Label.Sid=ss; sm->Label.Attributes=0x60;
        st=pST(dupro,TokenIntegrityLevel,sbuf,28);
        if(st!=(NTSTATUS)0xC0000022) cfails++;
        char tbuf[64]; ULONG tret=0;
        qst=pQT(dupro,TokenIntegrityLevel,tbuf,sizeof(tbuf),&tret);
        if(qst||((SID*)((TOKEN_MANDATORY_LABEL*)tbuf)->Label.Sid)->SubAuthority[0]!=12288) cfails++;
        CloseHandle(dupro);
      }
      if(toksrc2) CloseHandle(toksrc2);
      /* 3. registry: NKTest CombinedCycle=i set/query exact, Deep
            DwordVal still 42, no-WRITE_DAC SD set denied wineserver. */
      UNICODE_STRING kn, vn; HANDLE key=NULL; ULONG dispos=0;
      RtlInitUnicodeString(&kn,L"\\Registry\\Machine\\Software\\NKTest");
      InitializeObjectAttributes(&oa,&kn,OBJ_CASE_INSENSITIVE,NULL,NULL);
      st=pCK(&key,KEY_ALL_ACCESS,&oa,0,NULL,0,&dispos);
      if(st||!key) cfails++;
      if(key){
        DWORD cyc=(DWORD)i; RtlInitUnicodeString(&vn,L"CombinedCycle");
        if(pSV(key,&vn,0,REG_DWORD,&cyc,sizeof(cyc))) cfails++;
        char vb[256]; ULONG vl=0;
        if(pQV(key,&vn,2,vb,sizeof(vb),&vl)) cfails++;
        else { DWORD g=0; memcpy(&g,((KV_PARTIAL*)vb)->Data,4); if(g!=(DWORD)i) cfails++; }
        OBJECT_BASIC_INFORMATION bi; ULONG bl=0;
        if(pQ(key,ObjectBasicInformation,&bi,sizeof(bi),&bl)||bi.HandleCount!=1) cfails++;
        CloseHandle(key); key=NULL;
      }
      RtlInitUnicodeString(&kn,L"\\Registry\\Machine\\Software\\NKTest\\Sub\\Deep");
      InitializeObjectAttributes(&oa,&kn,OBJ_CASE_INSENSITIVE,NULL,NULL);
      HANDLE deep=NULL; st=pOK(&deep,KEY_QUERY_VALUE|READ_CONTROL,&oa); /* READ_CONTROL, no WRITE_DAC */
      if(st||!deep) cfails++;
      if(deep){
        RtlInitUnicodeString(&vn,L"DwordVal");
        char vb[256]; ULONG vl=0;
        if(pQV(deep,&vn,2,vb,sizeof(vb),&vl)) cfails++;
        else { DWORD g=0; memcpy(&g,((KV_PARTIAL*)vb)->Data,4); if(g!=42) cfails++; }
        char sdb[1024]; ULONG sdl=0;
        if(pQSD(deep,DACL_SECURITY_INFORMATION,sdb,sizeof(sdb),&sdl)) cfails++;
        st=pSSD(deep,DACL_SECURITY_INFORMATION,sdb);
        if(st!=(NTSTATUS)0xC0000022) cfails++;
        CloseHandle(deep);
      }
      /* 4. file SD + access router + Unicorn slice on one file handle:
            SD query/set-same, slice IOCTL exact, bogus-handle slice
            denied before slice, then deny-write SD -> write err=5 /
            read ok (router policy), restore -> write ok. */
      HANDLE fh=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ|READ_CONTROL|WRITE_DAC,
        FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
      if(fh==INVALID_HANDLE_VALUE) cfails++;
      else {
        char qb[1024]; ULONG qlen=0;
        if(pQSD(fh,DACL_SECURITY_INFORMATION,qb,sizeof(qb),&qlen)) cfails++;
        if(pSSD(fh,DACL_SECURITY_INFORMATION,qb)) cfails++;
        DWORD input=100+(DWORD)i; unsigned __int64 output=0;
        struct { NTSTATUS Status; ULONG_PTR Information; } iosb; memset(&iosb,0,sizeof(iosb));
        st=pIOCTL(fh,NULL,NULL,NULL,&iosb,0x00222000,&input,sizeof(input),&output,sizeof(output));
        if(st||iosb.Information!=8||output!=1100+(unsigned)i) cfails++;
        memset(&iosb,0,sizeof(iosb)); output=0;
        st=pIOCTL((HANDLE)(ULONG_PTR)0x1234,NULL,NULL,NULL,&iosb,0x00222000,
                  &input,sizeof(input),&output,sizeof(output));
        if(st!=(NTSTATUS)0xC0000008||output) cfails++;
        OBJECT_BASIC_INFORMATION bi; ULONG bl=0;
        if(pQ(fh,ObjectBasicInformation,&bi,sizeof(bi),&bl)||bi.HandleCount!=1) cfails++;
        /* deny Everyone write via copy-in SD */
        char dbuf[256]; memset(dbuf,0,sizeof(dbuf));
        SECURITY_DESCRIPTOR_RELATIVE *dsd=(void*)dbuf;
        dsd->Revision=1; dsd->Control=SE_SELF_RELATIVE|SE_DACL_PRESENT; dsd->Dacl=20;
        ACL *acl=(ACL*)(dbuf+20); acl->AclRevision=2; acl->AceCount=2;
        int asz=8;
        for(int a=0;a<2;a++){ BYTE *p=(BYTE*)acl+asz; ACE_HEADER *h=(void*)p;
          h->AceType=a==0?ACCESS_DENIED_ACE_TYPE:ACCESS_ALLOWED_ACE_TYPE;
          h->AceFlags=0; h->AceSize=20;
          *(DWORD*)(p+4)=a==0?FILE_WRITE_DATA:0x001f01ff;
          SID *sid=(SID*)(p+8); memset(sid,0,12); sid->Revision=1;
          sid->SubAuthorityCount=1; sid->IdentifierAuthority.Value[5]=1;
          sid->SubAuthority[0]=0; asz+=20; }
        acl->AclSize=asz;
        if(pSSD(fh,DACL_SECURITY_INFORMATION,dbuf)) cfails++;
        CloseHandle(fh); fh=NULL;
        HANDLE w=CreateFileA("C:\\NKTestFile.txt",GENERIC_WRITE,
          FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
        if(w!=INVALID_HANDLE_VALUE){cfails++;CloseHandle(w);}
        else if(GetLastError()!=5) cfails++;
        HANDLE r=CreateFileA("C:\\NKTestFile.txt",GENERIC_READ,
          FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
        if(r==INVALID_HANDLE_VALUE) cfails++; else CloseHandle(r);
        fh=CreateFileA("C:\\NKTestFile.txt",READ_CONTROL|WRITE_DAC,
          FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
        if(fh==INVALID_HANDLE_VALUE) cfails++;
        else { if(pSSD(fh,DACL_SECURITY_INFORMATION,corig)) cfails++; CloseHandle(fh); fh=NULL; }
        w=CreateFileA("C:\\NKTestFile.txt",GENERIC_WRITE,
          FILE_SHARE_READ|FILE_SHARE_WRITE,NULL,OPEN_EXISTING,0,NULL);
        if(w==INVALID_HANDLE_VALUE) cfails++; else CloseHandle(w);
      }
      /* 5. cross-module state after all denies: session 1, registry
            CombinedCycle=i, event handle baseline unchanged. */
      got_sid=0xFFFFFFFF; qst=pQT(tok,TokenSessionId,&got_sid,sizeof(got_sid),&sret);
      if(qst||got_sid!=1) cfails++;
      OBJECT_BASIC_INFORMATION ebi; ULONG ebl=0;
      if(pQ(ev,ObjectBasicInformation,&ebi,sizeof(ebi),&ebl)||ebi.HandleCount!=basehc) cfails++;
      printf("combined cycle=%d session=%lu rid=%lu slice_out=%lu cfails=%d\n",
        i,got_sid,rids[i],1100UL+(ULONG)i,cfails);
    }
    printf("checkpoint combined fails=%d\n",fails); printf("combined cycles=5 combined_fails=%d\n",cfails);
    fails+=cfails;
  }
  printf("om_probe fails=%d\n",fails);
  return fails?1:0;
}
