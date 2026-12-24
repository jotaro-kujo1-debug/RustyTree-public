
/* executive/RTL stubs for WRK hive*.o (own glue, no donor headers) */
void *VirtualAlloc(void*,unsigned long long,unsigned long,unsigned long);
int VirtualFree(void*,unsigned long long,unsigned long);
static void *zalloc(unsigned long long n){return VirtualAlloc(0,n?n:1,0x3000,4);}
static void zfree(void*p){VirtualFree(p,0,0x8000);}
static void zmemset(void*d,int c,unsigned long long n){unsigned char*p=d;while(n--)*p++=(unsigned char)c;}
typedef unsigned long ULONG; typedef void* PVOID; typedef unsigned char BOOLEAN;
typedef unsigned long long ULONG_PTR; typedef unsigned long long SIZE_T;
typedef void VOID; typedef char* PCH; typedef ULONG* PULONG;
typedef struct { ULONG SizeOfBitMap; PULONG Buffer; } RTL_BITMAP, *PRTL_BITMAP;
#define TRUE 1
#define FALSE 0
ULONG CmRegistryLogSizeLimit, CmpBootType, CmpDontGrowLogFile;
ULONG CmpFlushOnLockRelease, CmpMiniNTBoot, CmpSelfHeal;
ULONG CmpStashBufferSize, HvCheckBinDebug, HvCheckHiveDebug, HvRecoverDataDebug;
ULONG HvShutdownComplete;
PVOID CmpMachineHiveList, CmpStashBuffer, CmpStashBufferLock;
PVOID ExAllocatePoolWithTag(ULONG type, SIZE_T n, ULONG tag){(void)type;(void)tag;return zalloc(n);}
VOID ExFreePoolWithTag(PVOID p, ULONG tag){(void)tag;zfree(p);}
VOID CmpFree(PVOID p, ULONG q){(void)q;zfree(p);}
#define STUB0(n) ULONG_PTR n(){return 0;}
STUB0(CcPurgeCacheSection) STUB0(CmpAcquireFileObjectForFile)
/* CmCheckRegistry/CmpLazyFlush are FUNCTIONS in the donor
 * (cmchek.c/cmworker.c), not variables: defining them as
 * ULONGs made the first non-volatile HvMarkDirty call jump
 * into .data. CmpLazyFlush only arms the lazy-flush timer;
 * this membrane has no timer/DPC, so count the calls and
 * let explicit CmFlushKey do the writing (labelled limit). */
ULONG rt_lazy_flush_calls;
VOID CmpLazyFlush(VOID){ rt_lazy_flush_calls++; }
STUB0(CmCheckRegistry)
STUB0(CmpDereferenceHiveView)
STUB0(CmpDereferenceHiveViewWithLock)
#ifndef RT_CM_LOAD_REAL
STUB0(CmpDestroyHiveViewList)
#endif
#ifndef RT_CM_MOVE_REAL
STUB0(CmpDoFileSetSize)
#endif
STUB0(CmpFileWriteThroughCache)
STUB0(CmpFreeCmView) STUB0(CmpLogError) STUB0(CmpMapCmView)
STUB0(CmpMapThisBin) STUB0(CmpPinCmView) STUB0(CmpPrefetchHiveFile)
#ifndef RT_CM_SECURITY_REAL
STUB0(CmpRebuildSecurityCache)
#endif
STUB0(CmpReferenceHiveView)
STUB0(CmpReleaseGlobalQuota) STUB0(CmpTouchView) STUB0(CmpUnPinCmView)
STUB0(CmpUnmapCmView) STUB0(CmpUnmapCmViewSurroundingOffset)
STUB0(CmpUpdateSystemHiveHysteresis)
STUB0(IoSetThreadHardErrorMode)
STUB0(KeSignalGateBoostPriority) STUB0(KiAcquireGuardedMutex)
STUB0(KiCheckForKernelApcDelivery)
/* RTL bitmap: real, over ULONG words */
static VOID my_RtlInitializeBitMap(PRTL_BITMAP b, PULONG buf, ULONG size){
    b->SizeOfBitMap=size; b->Buffer=buf;}
/* Guard NULL/empty bitmaps (volatile storage before its first
 * bin: SizeOfBitMap=0, Buffer=NULL) like real Rtl: no reads. */
static VOID my_RtlClearAllBits(PRTL_BITMAP b){
    if(b->Buffer) zmemset(b->Buffer,0,((b->SizeOfBitMap+31)/32)*4);}
static VOID my_RtlClearBits(PRTL_BITMAP b, ULONG start, ULONG count){
    ULONG i; if(!b->Buffer) return;
    for(i=0;i<count;i++){ULONG bit=start+i;
        if(bit<b->SizeOfBitMap) b->Buffer[bit/32]&=~(1u<<(bit%32));}}
static VOID my_RtlSetBits(PRTL_BITMAP b, ULONG start, ULONG count){
    ULONG i; if(!b->Buffer) return;
    for(i=0;i<count;i++){ULONG bit=start+i;
        if(bit<b->SizeOfBitMap) b->Buffer[bit/32]|=(1u<<(bit%32));}}
static BOOLEAN my_RtlAreBitsClear(PRTL_BITMAP b, ULONG start, ULONG count){
    ULONG i; if(!b->Buffer) return TRUE;
    for(i=0;i<count;i++){ULONG bit=start+i;
        if(bit<b->SizeOfBitMap &&
           (b->Buffer[bit/32]&(1u<<(bit%32)))) return FALSE;} return TRUE;}
static ULONG my_RtlNumberOfSetBits(PRTL_BITMAP b){
    ULONG i,n=0; if(!b->Buffer) return 0;
    for(i=0;i<b->SizeOfBitMap;i++)
        if(b->Buffer[i/32]&(1u<<(i%32))) n++; return n;}
static ULONG my_DbgPrintEx(ULONG id, ULONG lvl, PCH fmt, ...){
    (void)id;(void)lvl;(void)fmt; return 0;}
static ULONG_PTR my_ZwStub(){return 0;}
/* HvpAddBin refuses to grow any storage (incl. first volatile
 * bin) when this is FALSE; membrane hive may grow in memory. */
ULONG_PTR CmpCanGrowSystemHive(){return 1;}
PVOID __imp_RtlInitializeBitMap=(PVOID)my_RtlInitializeBitMap;
PVOID __imp_RtlClearAllBits=(PVOID)my_RtlClearAllBits;
PVOID __imp_RtlClearBits=(PVOID)my_RtlClearBits;
PVOID __imp_RtlSetBits=(PVOID)my_RtlSetBits;
PVOID __imp_RtlAreBitsClear=(PVOID)my_RtlAreBitsClear;
PVOID __imp_RtlNumberOfSetBits=(PVOID)my_RtlNumberOfSetBits;
PVOID __imp_DbgPrintEx=(PVOID)my_DbgPrintEx;
PVOID __imp_ZwFlushBuffersFile=(PVOID)my_ZwStub;
PVOID __imp_ZwQueryInformationFile=(PVOID)my_ZwStub;
PVOID __imp_ZwQueryVolumeInformationFile=(PVOID)my_ZwStub;
/* RTL unicode helpers cmname/cmindex/cmvalue reference: real ASCII
 * upcase + compare (registry names here are ASCII; non-ASCII passes
 * through unchanged, compare stays exact for those code units). */
typedef unsigned short WCHAR_; typedef long LONG_;
static WCHAR_ my_RtlUpcaseUnicodeChar(WCHAR_ c){
    if(c>='a'&&c<='z') return (WCHAR_)(c-'a'+'A'); return c;}
typedef struct { unsigned short Length; unsigned short MaximumLength;
                 WCHAR_ *Buffer; } USTR_;
static LONG_ my_RtlCompareUnicodeString(USTR_ *a, USTR_ *b, BOOLEAN ci){
    ULONG i, na=a->Length/2, nb=b->Length/2, n=na<nb?na:nb;
    for(i=0;i<n;i++){ WCHAR_ ca=a->Buffer[i], cb=b->Buffer[i];
        if(ci){ ca=my_RtlUpcaseUnicodeChar(ca); cb=my_RtlUpcaseUnicodeChar(cb); }
        if(ca!=cb) return (LONG_)ca-(LONG_)cb; }
    if(na==nb) return 0; return na<nb?-1:1;}
PVOID __imp_RtlUpcaseUnicodeChar=(PVOID)my_RtlUpcaseUnicodeChar;
PVOID __imp_RtlCompareUnicodeString=(PVOID)my_RtlCompareUnicodeString;

/* Push locks: real single-thread state in the lock word.
 * Low 16 bits = shared depth, high 16 bits = exclusive depth.
 * Release drops exclusive first, then shared; total depth is
 * what must balance. Not SMP: membrane is one thread. */
void ExitProcess(unsigned long);
typedef unsigned long long *PLOCKWORD;
void ExfAcquirePushLockShared(PLOCKWORD l){ *l += 1; }
void ExfAcquirePushLockExclusive(PLOCKWORD l){ *l += 0x10000; }
void ExfReleasePushLock(PLOCKWORD l){
    if (*l >= 0x10000) *l -= 0x10000;
    else if (*l > 0) *l -= 1;
    else ExitProcess(4); /* release of unheld push lock: loud */
}
