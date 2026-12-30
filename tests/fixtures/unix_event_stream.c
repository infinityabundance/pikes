/* Minimal event-socket reader fixture for adapter reactor fairness tests.
 * Connects as a separate process (distinct SO_PEERCRED pid) and copies raw
 * event lines to stdout so a test process can measure event delivery latency
 * independently of its own request connections. */
#include <errno.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc != 2 ||
        strlen(argv[1]) >= sizeof(((struct sockaddr_un *)0)->sun_path)) {
        fprintf(stderr, "usage: unix_event_stream SOCKET\n");
        return 2;
    }
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return 1;
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    strncpy(addr.sun_path, argv[1], sizeof(addr.sun_path) - 1);
    if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) != 0) {
        close(fd);
        return 1;
    }
    if (write(STDOUT_FILENO, "EVENT_READY\n", 12) != 12) return 1;
    char buf[4096];
    for (;;) {
        ssize_t n = read(fd, buf, sizeof(buf));
        if (n > 0) {
            size_t offset = 0;
            while (offset < (size_t)n) {
                ssize_t written = write(STDOUT_FILENO, buf + offset, (size_t)n - offset);
                if (written <= 0) return 0;
                offset += (size_t)written;
            }
        } else if (n == 0) {
            return 0;
        } else if (errno != EINTR) {
            return 0;
        }
    }
}
