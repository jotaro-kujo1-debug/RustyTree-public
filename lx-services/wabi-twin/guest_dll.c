/* Own genuine-shape guest DLL stub (mingw PE32+). One source, three
   builds: user/kernel/gdi. Export is the guest-visible entry; the
   thunk seam intercepts the call before any guest DLL body runs and
   a native Unix answerer answers behind it (Wabi three-DLL shape:
   native user/kernel/gdi under genuine upper DLLs). NK/win32k sit
   behind kernel/user answerers in the real shape; here records. */
#ifndef RT_DLL_KIND
#define RT_DLL_KIND 1
#endif
__declspec(dllexport) unsigned int RtAnswer(unsigned int a, unsigned int b)
{
#if RT_DLL_KIND == 1
    return a + b + 1000u;          /* user.dll  -> win32k/window */
#elif RT_DLL_KIND == 2
    return a * b + 2000u;          /* kernel.dll -> NK/object    */
#else
    return (a ^ b) + 3000u;        /* gdi.dll   -> present       */
#endif
}
