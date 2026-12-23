#define UNALIGNED
#define __nullterminated
#define _interlockedbittestandset wrk_interlockedbittestandset
#define _interlockedbittestandreset wrk_interlockedbittestandreset
#define _interlockedbittestandset64 wrk_interlockedbittestandset64
#define _interlockedbittestandreset64 wrk_interlockedbittestandreset64
typedef void *PSYSTEM_HANDLE_TABLE_ENTRY_INFO;
typedef void *PSYSTEM_HANDLE_TABLE_ENTRY_INFO_EX;
typedef void *PSYSTEM_HANDLE_INFORMATION;
typedef void *PSYSTEM_HANDLE_INFORMATION_EX;
typedef void *PSYSTEM_FILECACHE_INFORMATION;
typedef void *PSYSTEM_HOTPATCH_CODE_INFORMATION;
typedef unsigned long long TRACEHANDLE;
#define try do if(1)
#define except(x) else if(0)
#define finally
#define leave break
#define __try do if(1)
#define __except(x) else if(0)
#define __finally
#define __leave break
#define _exception_code wrk_exception_code
#define _exception_info wrk_exception_info
#define _abnormal_termination wrk_abnormal_termination
unsigned long wrk_exception_code(void);
void *wrk_exception_info(void);
int wrk_abnormal_termination(void);
#define EVENT_TRACE_TYPE_REGCREATE 0x10
#define EVENT_TRACE_TYPE_REGOPEN 0x11
#define EVENT_TRACE_TYPE_REGKCBDMP 0x12
#define EVENT_TRACE_TYPE_REGENUMERATEKEY 0x13
#define EVENT_TRACE_TYPE_REGENUMERATEVALUEKEY 0x14
#define EVENT_TRACE_TYPE_REGQUERY 0x15
#define EVENT_TRACE_TYPE_REGQUERYVALUE 0x16
#define EVENT_TRACE_TYPE_REGDELETE 0x17
#define EVENT_TRACE_TYPE_REGDELETEVALUE 0x18
#define EVENT_TRACE_TYPE_REGFLUSH 0x19
#undef except
#undef finally
#undef __except
#undef __finally
#define except(x) else if(0)
#define finally while(0); if(1)
#define __except(x) else if(0)
#define __finally while(0); if(1)
#define EVENT_TRACE_TYPE_REGSETINFORMATION 0x1a
#define EVENT_TRACE_TYPE_REGSETVALUE 0x1b
#define EVENT_TRACE_TYPE_REGQUERYMULTIPLEVALUE 0x1c
#undef try
#undef __try
#undef finally
#undef __finally
#undef leave
#undef __leave
#define try if(1)
#define __try if(1)
#define finally
#define __finally
#define leave
#define __leave
