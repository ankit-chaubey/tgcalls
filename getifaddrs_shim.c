// LD_PRELOAD shim for Android/Termux. The real getifaddrs() returns nothing
// useful there and NTgCalls needs it, so this hands back one fake wlan0 with
// the local IPv4 address the routing table picks for outgoing traffic.
//
// Build: clang -shared -fPIC -O2 -Wall -o getifaddrs_shim.so getifaddrs_shim.c

#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <ifaddrs.h>
#include <net/if.h>
#include <netinet/in.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

// Drops LD_PRELOAD from our own environment so child processes (ffmpeg, sh)
// don't load the shim too. It stays active in this process.
__attribute__((constructor))
static void shim_init(void) {
    unsetenv("LD_PRELOAD");
}

// One allocation holds everything, so freeifaddrs is a single free().
// ifa must stay the first member.
struct fake_ifaddrs {
    struct ifaddrs ifa;
    struct sockaddr_in addr;
    struct sockaddr_in mask;
    char name[IFNAMSIZ];
};

// Connects a UDP socket to a public address (nothing is sent) and reads back
// which local address the kernel chose.
static int local_ipv4(uint32_t *out) {
    int s = socket(AF_INET, SOCK_DGRAM, 0);
    if (s < 0) return -1;

    struct sockaddr_in remote;
    memset(&remote, 0, sizeof remote);
    remote.sin_family = AF_INET;
    remote.sin_port = htons(53);
    inet_pton(AF_INET, "8.8.8.8", &remote.sin_addr);

    struct sockaddr_in local;
    socklen_t len = sizeof local;
    memset(&local, 0, sizeof local);

    int ok = connect(s, (struct sockaddr *)&remote, sizeof remote) == 0 &&
             getsockname(s, (struct sockaddr *)&local, &len) == 0 &&
             local.sin_family == AF_INET;
    int saved = errno;
    close(s);
    if (!ok) {
        errno = saved;
        return -1;
    }
    *out = local.sin_addr.s_addr;
    return 0;
}

int getifaddrs(struct ifaddrs **ifap) {
    uint32_t ip;
    if (local_ipv4(&ip) < 0) return -1;

    struct fake_ifaddrs *f = calloc(1, sizeof *f);
    if (!f) {
        errno = ENOMEM;
        return -1;
    }

    strncpy(f->name, "wlan0", IFNAMSIZ - 1);

    f->addr.sin_family = AF_INET;
    f->addr.sin_addr.s_addr = ip;
    f->mask.sin_family = AF_INET;
    f->mask.sin_addr.s_addr = htonl(0xffffff00);

    f->ifa.ifa_name = f->name;
    f->ifa.ifa_flags = IFF_UP | IFF_RUNNING;
    f->ifa.ifa_addr = (struct sockaddr *)&f->addr;
    f->ifa.ifa_netmask = (struct sockaddr *)&f->mask;

    *ifap = &f->ifa;
    return 0;
}

void freeifaddrs(struct ifaddrs *ifa) {
    free(ifa);
}
