/* guest_answerer - membrane stand-in for the VM Windows-kernel side
 * of the application splitter. Own code.
 *
 * This is a separate Linux process holding registry-shaped truth
 * (keys/values in its own memory, guest handles issued here) and
 * answering the channel protocol from rt_appsplit.h. It is NOT a VM,
 * NOT NK, NOT a Windows kernel. Next piece replaces this process
 * with the same router/channel landing in the Mikals guest seat
 * answerer; the wire and the split stay, the far end becomes real.
 */
#define _GNU_SOURCE
#include "rt_appsplit.h"

#include <arpa/inet.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

#define MAX_KEYS 32
#define MAX_VALUES 32

typedef struct {
    char name[RT_APPSPLIT_MAX_NAME + 1];
    uint8_t data[RT_APPSPLIT_MAX_DATA];
    uint32_t len;
    int used;
} regvalue_t;

typedef struct {
    uint64_t guest_handle;
    char name[RT_APPSPLIT_MAX_NAME + 1];
    regvalue_t values[MAX_VALUES];
    int used;
} regkey_t;

static regkey_t g_keys[MAX_KEYS];
static uint64_t g_next_handle = 0x1000; /* raw guest handles */

static int read_all(int fd, void *buf, size_t len)
{
    uint8_t *p = (uint8_t *)buf;
    while (len > 0) {
        ssize_t n = read(fd, p, len);
        if (n <= 0) return -1;
        p += n;
        len -= (size_t)n;
    }
    return 0;
}

static int write_all(int fd, const void *buf, size_t len)
{
    const uint8_t *p = (const uint8_t *)buf;
    while (len > 0) {
        ssize_t n = write(fd, p, len);
        if (n <= 0) return -1;
        p += n;
        len -= (size_t)n;
    }
    return 0;
}

static regkey_t *find_key(uint64_t guest_handle)
{
    for (int i = 0; i < MAX_KEYS; i++)
        if (g_keys[i].used && g_keys[i].guest_handle == guest_handle)
            return &g_keys[i];
    return NULL;
}

int main(int argc, char **argv)
{
    if (argc != 2) {
        fprintf(stderr, "usage: guest_answerer <port>\n");
        return 2;
    }
    int port = atoi(argv[1]);
    int ls = socket(AF_INET, SOCK_STREAM, 0);
    if (ls < 0) { perror("socket"); return 1; }
    int one = 1;
    setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    struct sockaddr_in addr;
    memset(&addr, 0, sizeof addr);
    addr.sin_family = AF_INET;
    addr.sin_port = htons((uint16_t)port);
    addr.sin_addr.s_addr = htonl(0x7f000001u);
    if (bind(ls, (struct sockaddr *)&addr, sizeof addr) != 0 ||
        listen(ls, 1) != 0) {
        perror("bind/listen");
        return 1;
    }
    printf("guest_answerer READY port=%d pid=%ld (membrane stand-in, "
           "not a VM, not NK)\n", port, (long)getpid());
    fflush(stdout);

    int fd = accept(ls, NULL, NULL);
    if (fd < 0) { perror("accept"); return 1; }
    printf("guest_answerer channel accepted\n");
    fflush(stdout);

    for (;;) {
        rt_appsplit_req req;
        if (read_all(fd, &req, sizeof req) != 0) break;
        if (req.magic != RT_APPSPLIT_MAGIC ||
            req.name_len > RT_APPSPLIT_MAX_NAME ||
            req.data_len > RT_APPSPLIT_MAX_DATA)
            break; /* malformed wire: drop channel, fail closed */
        char name[RT_APPSPLIT_MAX_NAME + 1] = {0};
        uint8_t data[RT_APPSPLIT_MAX_DATA] = {0};
        if (req.name_len && read_all(fd, name, req.name_len) != 0) break;
        if (req.data_len && read_all(fd, data, req.data_len) != 0) break;

        rt_appsplit_resp resp;
        memset(&resp, 0, sizeof resp);
        resp.magic = RT_APPSPLIT_MAGIC;
        resp.status = RT_STATUS_NOT_IMPLEMENTED;
        uint8_t out[RT_APPSPLIT_MAX_DATA] = {0};

        switch (req.ssn) {
        case RT_SSN_CREATE_KEY: {
            regkey_t *k = NULL;
            for (int i = 0; i < MAX_KEYS; i++)
                if (g_keys[i].used && strcmp(g_keys[i].name, name) == 0)
                    k = &g_keys[i];
            if (!k) {
                for (int i = 0; i < MAX_KEYS; i++)
                    if (!g_keys[i].used) { k = &g_keys[i]; break; }
                if (k) {
                    memset(k, 0, sizeof *k);
                    k->used = 1;
                    k->guest_handle = ++g_next_handle;
                    snprintf(k->name, sizeof k->name, "%s", name);
                }
            }
            if (k) {
                resp.status = RT_STATUS_SUCCESS;
                resp.guest_handle = k->guest_handle;
                printf("guest_create name=%s guest_handle=0x%llx\n",
                       k->name, (unsigned long long)k->guest_handle);
            } else {
                resp.status = RT_STATUS_INVALID_PARAMETER;
            }
            break;
        }
        case RT_SSN_SET_VALUE_KEY: {
            regkey_t *k = find_key(req.guest_handle);
            if (!k) { resp.status = RT_STATUS_INVALID_HANDLE; break; }
            regvalue_t *v = NULL;
            for (int i = 0; i < MAX_VALUES; i++)
                if (k->values[i].used &&
                    strcmp(k->values[i].name, name) == 0)
                    v = &k->values[i];
            if (!v)
                for (int i = 0; i < MAX_VALUES; i++)
                    if (!k->values[i].used) { v = &k->values[i]; break; }
            if (!v) { resp.status = RT_STATUS_INVALID_PARAMETER; break; }
            memset(v, 0, sizeof *v);
            v->used = 1;
            snprintf(v->name, sizeof v->name, "%s", name);
            memcpy(v->data, data, req.data_len);
            v->len = req.data_len;
            resp.status = RT_STATUS_SUCCESS;
            printf("guest_set key=%s value=%s len=%u\n",
                   k->name, v->name, v->len);
            break;
        }
        case RT_SSN_QUERY_VALUE_KEY: {
            regkey_t *k = find_key(req.guest_handle);
            if (!k) { resp.status = RT_STATUS_INVALID_HANDLE; break; }
            regvalue_t *v = NULL;
            for (int i = 0; i < MAX_VALUES; i++)
                if (k->values[i].used &&
                    strcmp(k->values[i].name, name) == 0)
                    v = &k->values[i];
            if (!v) {
                resp.status = RT_STATUS_OBJECT_NAME_NOT_FOUND;
                printf("guest_query key=%s value=%s missing\n",
                       k->name, name);
                break;
            }
            memcpy(out, v->data, v->len);
            resp.data_len = v->len;
            resp.status = RT_STATUS_SUCCESS;
            printf("guest_query key=%s value=%s len=%u\n",
                   k->name, v->name, v->len);
            break;
        }
        case RT_SSN_CLOSE_KEY: {
            regkey_t *k = find_key(req.guest_handle);
            if (!k) { resp.status = RT_STATUS_INVALID_HANDLE; break; }
            printf("guest_close key=%s guest_handle=0x%llx\n",
                   k->name, (unsigned long long)k->guest_handle);
            k->used = 0;
            resp.status = RT_STATUS_SUCCESS;
            break;
        }
        default:
            printf("guest_unknown ssn=0x%x refused\n", req.ssn);
            break;
        }
        fflush(stdout);
        if (write_all(fd, &resp, sizeof resp) != 0) break;
        if (resp.data_len && write_all(fd, out, resp.data_len) != 0) break;
    }
    printf("guest_answerer channel closed, exiting\n");
    fflush(stdout);
    close(fd);
    close(ls);
    return 0;
}
