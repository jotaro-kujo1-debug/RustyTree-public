/* rt_lxagent.c - guest agent exe + portable core. Own code.
 * Windows build (mingw): main() opens \\.\lxcore, registers the
 * mailbox, serves reverse dispatch until idle/request cap or
 * error, unregisters, exact exit code. Linux build: core only,
 * membrane harness (test_lxagent.c) drives it vs labelled stub.
 * Never run in a guest yet; driver skeleton never loaded. */
#include "rt_lxagent.h"
#include <string.h>

void rt_lxagent_handle(struct rt_lxagent_state *state,
                       const struct rt_dispatch_req *req,
                       struct rt_dispatch_resp *resp)
{
    memset(resp, 0, sizeof(*resp));
    resp->status = RT_STATUS_NOT_IMPLEMENTED;
    if (!state || !req)
        return;
    if (req->in_len > RT_LX_MAILBOX_PAYLOAD) {
        resp->status = RT_STATUS_BUFFER_TOO_SMALL;
        state->failed++;
        return;
    }
    switch (req->number) {
    case RT_REV_NT_QUERY: /* control: payload query name */
        if (req->in_len < 5 || memcmp(req->payload, "build", 5) != 0)
            break; /* unknown query, fail closed */
        if (!state->build_fn)
            break; /* no guest-truth provider, fail closed */
        {
            uint32_t build = state->build_fn(state->build_ctx);
            if (!build)
                break; /* provider does not know, no fake build */
            memcpy(resp->payload, &build, 4);
            resp->out_len = 4;
            resp->result = (int64_t)build;
            resp->status = RT_STATUS_SUCCESS;
        }
        break;
    case RT_REV_CREATE_PROCESS: { /* control, interop: exe path */
        char path[RT_LX_MAILBOX_PAYLOAD];
        uint32_t pid = 0, i;
        rt_status st;
        if (!req->in_len || req->in_len >= sizeof(path)) {
            resp->status = RT_STATUS_INVALID_PARAMETER;
            break;
        }
        for (i = 0; i < req->in_len; i++) {
            if (!req->payload[i]) { /* embedded NUL: truncated lie */
                resp->status = RT_STATUS_INVALID_PARAMETER;
                break;
            }
            path[i] = (char)req->payload[i];
        }
        if (resp->status == RT_STATUS_INVALID_PARAMETER)
            break;
        path[req->in_len] = '\0';
        if (!state->spawn_fn)
            break; /* no spawner wired, fail closed */
        st = state->spawn_fn(state->spawn_ctx, path, &pid);
        if (st != RT_STATUS_SUCCESS || !pid) {
            resp->status = st != RT_STATUS_SUCCESS
                               ? st : RT_STATUS_NOT_IMPLEMENTED;
            break;
        }
        resp->result = (int64_t)pid;
        resp->status = RT_STATUS_SUCCESS;
        break;
    }
    case RT_REV_WINDOW_INPUT: { /* data: lxwin-shaped input */
        struct rt_window_input ev;
        if (req->in_len != sizeof(ev)) {
            resp->status = RT_STATUS_INVALID_PARAMETER;
            break;
        }
        memcpy(&ev, req->payload, sizeof(ev));
        if (ev.type < RT_WIN_CONFIGURE || ev.type > RT_WIN_KEY) {
            resp->status = RT_STATUS_INVALID_PARAMETER;
            break;
        }
        /* Record only. No input injection claimed: guest window
         * delivery wiring is a later arm, labelled in README. */
        state->last_window = ev.window;
        state->last_win_type = ev.type;
        state->last_x = ev.x;
        state->last_y = ev.y;
        state->last_key_code = ev.code;
        state->last_key_state = ev.state;
        resp->result = (int64_t)ev.type;
        resp->status = RT_STATUS_SUCCESS;
        break;
    }
    default:
        break; /* unknown reverse number, fail closed */
    }
    state->handled++;
    if (resp->status != RT_STATUS_SUCCESS)
        state->failed++;
}

int rt_lxagent_run(struct rt_lxagent_state *state,
                   const struct rt_lxagent_transport *transport,
                   uint64_t max_requests, uint64_t max_idle_polls)
{
    uint64_t done = 0, idle = 0;
    int exit_code = RT_AGENT_EXIT_OK;

    if (!state || !transport || !transport->register_agent ||
        !transport->get_pending || !transport->complete_pending ||
        !transport->unregister_agent)
        return RT_AGENT_EXIT_BAD_ARGS;
    if (transport->register_agent(transport->ctx) != RT_STATUS_SUCCESS)
        return RT_AGENT_EXIT_REGISTER_FAIL;

    while (!max_requests || done < max_requests) {
        struct rt_dispatch_req req;
        struct rt_dispatch_resp resp;
        rt_status st = transport->get_pending(transport->ctx, &req);
        if (st == RT_STATUS_WAIT_TIMEOUT) {
            idle++;
            if (max_idle_polls && idle > max_idle_polls)
                break;
            if (transport->idle_wait)
                transport->idle_wait(transport->ctx);
            continue;
        }
        if (st != RT_STATUS_SUCCESS) {
            exit_code = RT_AGENT_EXIT_GET_FAIL;
            break;
        }
        idle = 0;
        rt_lxagent_handle(state, &req, &resp);
        if (transport->complete_pending(transport->ctx, &resp) !=
            RT_STATUS_SUCCESS) {
            exit_code = RT_AGENT_EXIT_COMPLETE_FAIL;
            break;
        }
        done++;
    }
    if (transport->unregister_agent(transport->ctx) !=
            RT_STATUS_SUCCESS &&
        exit_code == RT_AGENT_EXIT_OK)
        exit_code = RT_AGENT_EXIT_UNREGISTER_FAIL;
    return exit_code;
}

#ifdef _WIN32
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

/* Guest-truth providers, real Win32/NT answers. */
typedef LONG (WINAPI *rt_rtl_get_version_fn)(OSVERSIONINFOW *);
static uint32_t win_build(void *ctx)
{
    OSVERSIONINFOW vi;
    HMODULE ntdll;
    rt_rtl_get_version_fn fn;
    (void)ctx;
    memset(&vi, 0, sizeof(vi));
    vi.dwOSVersionInfoSize = sizeof(vi);
    ntdll = GetModuleHandleW(L"ntdll.dll");
    if (!ntdll)
        return 0;
    fn = (rt_rtl_get_version_fn)(void *)GetProcAddress(
        ntdll, "RtlGetVersion");
    if (!fn || fn(&vi) != 0)
        return 0; /* unknown build, fail closed upstream */
    return (uint32_t)vi.dwBuildNumber;
}
static rt_status win_spawn(void *ctx, const char *path, uint32_t *pid_out)
{
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    char cmd[RT_LX_MAILBOX_PAYLOAD];
    (void)ctx;
    memset(&si, 0, sizeof(si));
    si.cb = sizeof(si);
    memset(&pi, 0, sizeof(pi));
    if (strlen(path) >= sizeof(cmd))
        return RT_STATUS_BUFFER_TOO_SMALL;
    strcpy(cmd, path);
    if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL,
                        &si, &pi))
        return (rt_status)0xC0000001; /* STATUS_UNSUCCESSFUL */
    *pid_out = (uint32_t)pi.dwProcessId;
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return RT_STATUS_SUCCESS;
}

/* Mailbox transport over \\.\lxcore DeviceIoControl. */
#define RT_IOCTL(fn) CTL_CODE(FILE_DEVICE_UNKNOWN, (fn), \
                              METHOD_BUFFERED, FILE_ANY_ACCESS)
struct win_mailbox { HANDLE dev; };
static rt_status win_register(void *ctx)
{
    struct win_mailbox *m = ctx;
    DWORD got = 0;
    return DeviceIoControl(m->dev, RT_IOCTL(RT_LX_FN_REGISTER_AGENT),
                           NULL, 0, NULL, 0, &got, NULL)
               ? RT_STATUS_SUCCESS : RT_STATUS_NOT_IMPLEMENTED;
}
static rt_status win_get_pending(void *ctx, struct rt_dispatch_req *req)
{
    struct win_mailbox *m = ctx;
    DWORD got = 0;
    if (!DeviceIoControl(m->dev, RT_IOCTL(RT_LX_FN_GET_PENDING),
                         NULL, 0, req, sizeof(*req), &got, NULL)) {
        /* Driver STATUS_TIMEOUT surfaces as ERROR_TIMEOUT. */
        return GetLastError() == ERROR_TIMEOUT
                   ? RT_STATUS_WAIT_TIMEOUT
                   : RT_STATUS_NOT_IMPLEMENTED;
    }
    return got == sizeof(*req) ? RT_STATUS_SUCCESS
                               : RT_STATUS_BUFFER_TOO_SMALL;
}
static rt_status win_complete(void *ctx,
                              const struct rt_dispatch_resp *resp)
{
    struct win_mailbox *m = ctx;
    DWORD got = 0;
    return DeviceIoControl(m->dev, RT_IOCTL(RT_LX_FN_COMPLETE_PENDING),
                           (LPVOID)resp, sizeof(*resp), NULL, 0,
                           &got, NULL)
               ? RT_STATUS_SUCCESS : RT_STATUS_NOT_IMPLEMENTED;
}
static rt_status win_unregister(void *ctx)
{
    struct win_mailbox *m = ctx;
    DWORD got = 0;
    return DeviceIoControl(m->dev, RT_IOCTL(RT_LX_FN_UNREGISTER_AGENT),
                           NULL, 0, NULL, 0, &got, NULL)
               ? RT_STATUS_SUCCESS : RT_STATUS_NOT_IMPLEMENTED;
}
static void win_idle(void *ctx) { (void)ctx; Sleep(10); }

int main(int argc, char **argv)
{
    uint64_t max_requests = 0, max_idle = 0;
    int i, exit_code;
    HANDLE dev;
    struct win_mailbox mailbox;
    struct rt_lxagent_state state;
    struct rt_lxagent_transport transport;

    for (i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--max-requests") && i + 1 < argc)
            max_requests = strtoull(argv[++i], NULL, 10);
        else if (!strcmp(argv[i], "--max-idle-polls") && i + 1 < argc)
            max_idle = strtoull(argv[++i], NULL, 10);
        else {
            fprintf(stderr,
                    "usage: rt_lxagent [--max-requests N] "
                    "[--max-idle-polls N]\n");
            return RT_AGENT_EXIT_BAD_ARGS;
        }
    }
    dev = CreateFileA("\\\\.\\lxcore", GENERIC_READ | GENERIC_WRITE,
                      0, NULL, OPEN_EXISTING, 0, NULL);
    if (dev == INVALID_HANDLE_VALUE) {
        fprintf(stderr, "rt_lxagent: open \\\\.\\lxcore failed gle=%lu\n",
                (unsigned long)GetLastError());
        return RT_AGENT_EXIT_OPEN_FAIL;
    }
    mailbox.dev = dev;
    memset(&state, 0, sizeof(state));
    state.build_fn = win_build;
    state.spawn_fn = win_spawn;
    memset(&transport, 0, sizeof(transport));
    transport.ctx = &mailbox;
    transport.register_agent = win_register;
    transport.get_pending = win_get_pending;
    transport.complete_pending = win_complete;
    transport.unregister_agent = win_unregister;
    transport.idle_wait = win_idle;

    exit_code = rt_lxagent_run(&state, &transport, max_requests,
                               max_idle);
    fprintf(stderr,
            "rt_lxagent: exit=%d handled=%llu failed=%llu\n",
            exit_code, (unsigned long long)state.handled,
            (unsigned long long)state.failed);
    CloseHandle(dev);
    return exit_code;
}
#endif /* _WIN32 */
