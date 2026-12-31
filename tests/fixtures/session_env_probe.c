/* D257 launch-environment probe fixture.
 *
 * Usage: session_env_probe OUT
 *
 * Dumps the complete process environment as KEY=value lines, then derives the
 * session service endpoints solely from that environment and connects to each
 * one through the real Unix sockets:
 *   WAYLAND_DISPLAY                     (Pikes authority socket)
 *   DBUS_SESSION_BUS_ADDRESS            (unix:path=<bus>)
 *   $XDG_RUNTIME_DIR/pulse/native
 *   $XDG_RUNTIME_DIR/pipewire-0
 *   $XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock (j/status)
 *
 * Appends probe_<name>=ok|fail:<errno>, probe_hypr=ok|bad|fail:<errno>,
 * probe_pid=<pid> and probe_done=1. With PIKES_PROBE_KEEP=1 all descriptors
 * stay open and the process waits until signaled, exercising retained session
 * connections across adapter reload/replacement.
 */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

static int join_path(char *out, size_t size, const char *dir, const char *rest) {
    if (!dir || !rest || dir[0] == '\0') {
        errno = EINVAL;
        return -1;
    }
    int written = snprintf(out, size, "%s%s%s", dir, rest[0] == '/' ? "" : "/", rest);
    if (written < 0 || (size_t)written >= size) {
        errno = ENAMETOOLONG;
        return -1;
    }
    return 0;
}

static int bus_path(const char *address, char *out, size_t size) {
    if (!address || address[0] == '\0') {
        errno = EINVAL;
        return -1;
    }
    const char *cursor = address;
    const char *needle = "unix:path=";
    while ((cursor = strstr(cursor, needle)) != NULL) {
        if (cursor == address || cursor[-1] == ';') {
            cursor += strlen(needle);
            const char *end = strchr(cursor, ';');
            size_t len = end ? (size_t)(end - cursor) : strlen(cursor);
            if (len == 0 || len >= size) {
                errno = EINVAL;
                return -1;
            }
            memcpy(out, cursor, len);
            out[len] = '\0';
            return 0;
        }
        cursor++;
    }
    errno = EINVAL;
    return -1;
}

static int connect_unix(const char *path) {
    if (!path || path[0] == '\0') {
        errno = EINVAL;
        return -1;
    }
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) {
        return -1;
    }
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    if (strlen(path) >= sizeof(addr.sun_path)) {
        close(fd);
        errno = ENAMETOOLONG;
        return -1;
    }
    strncpy(addr.sun_path, path, sizeof(addr.sun_path) - 1);
    if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) != 0) {
        int saved = errno;
        close(fd);
        errno = saved;
        return -1;
    }
    return fd;
}

static void write_connect(FILE *out, const char *name, int fd) {
    if (fd >= 0) {
        fprintf(out, "%s=ok\n", name);
    } else {
        fprintf(out, "%s=fail:%d\n", name, errno);
    }
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "usage: session_env_probe OUT\n");
        return 2;
    }
    FILE *out = fopen(argv[1], "w");
    if (!out) {
        return 1;
    }
    extern char **environ;
    for (char **entry = environ; *entry; entry++) {
        fputs(*entry, out);
        fputc('\n', out);
    }

    const char *xdg = getenv("XDG_RUNTIME_DIR");
    const char *display = getenv("WAYLAND_DISPLAY");
    const char *signature = getenv("HYPRLAND_INSTANCE_SIGNATURE");
    char wayland_path[256];
    char bus_socket[256];
    char pulse_path[256];
    char pipewire_path[256];
    char hypr_path[256];
    int path_ok = 0;

    if (display && display[0] == '/') {
        snprintf(wayland_path, sizeof(wayland_path), "%s", display);
        path_ok = 1;
    } else if (display && join_path(wayland_path, sizeof(wayland_path), xdg, display) == 0) {
        path_ok = 1;
    }
    if (!path_ok) {
        errno = EINVAL;
    }
    int wayland_fd = path_ok ? connect_unix(wayland_path) : -1;
    write_connect(out, "probe_wayland", wayland_fd);

    char bus_addr[256];
    int bus_addr_ok = bus_path(getenv("DBUS_SESSION_BUS_ADDRESS"), bus_addr, sizeof(bus_addr)) == 0;
    int bus_fd = bus_addr_ok ? connect_unix(bus_addr) : -1;
    if (!bus_addr_ok) {
        errno = EINVAL;
    }
    write_connect(out, "probe_bus", bus_fd);

    int pulse_ok = join_path(pulse_path, sizeof(pulse_path), xdg, "pulse/native") == 0;
    int pulse_fd = pulse_ok ? connect_unix(pulse_path) : -1;
    if (!pulse_ok) {
        errno = EINVAL;
    }
    write_connect(out, "probe_pulse", pulse_fd);

    int pipewire_ok = join_path(pipewire_path, sizeof(pipewire_path), xdg, "pipewire-0") == 0;
    int pipewire_fd = pipewire_ok ? connect_unix(pipewire_path) : -1;
    if (!pipewire_ok) {
        errno = EINVAL;
    }
    write_connect(out, "probe_pipewire", pipewire_fd);

    int hypr_fd = -1;
    int hypr_sent = 0;
    char hypr_dir[128];
    if (signature && signature[0] != '\0' && xdg &&
        join_path(hypr_dir, sizeof(hypr_dir), xdg, "hypr") == 0) {
        char relative[160];
        int written = snprintf(relative, sizeof(relative), "%s/.socket.sock", signature);
        if (written > 0 && (size_t)written < sizeof(relative) &&
            join_path(hypr_path, sizeof(hypr_path), hypr_dir, relative) == 0) {
            hypr_fd = connect_unix(hypr_path);
            if (hypr_fd >= 0) {
                const char request[] = "j/status";
                if (write(hypr_fd, request, sizeof(request) - 1) ==
                    (ssize_t)(sizeof(request) - 1)) {
                    shutdown(hypr_fd, SHUT_WR);
                    hypr_sent = 1;
                }
            }
        }
    }
    if (hypr_fd < 0 || !hypr_sent) {
        int saved = hypr_fd < 0 ? errno : EIO;
        if (hypr_fd >= 0) {
            close(hypr_fd);
        }
        hypr_fd = -1;
        fprintf(out, "probe_hypr=fail:%d\n", saved);
    } else {
        char response[512];
        size_t total = 0;
        while (total + 1 < sizeof(response)) {
            ssize_t n = read(hypr_fd, response + total, sizeof(response) - 1 - total);
            if (n > 0) {
                total += (size_t)n;
            } else if (n < 0 && errno == EINTR) {
                continue;
            } else {
                break;
            }
        }
        response[total] = '\0';
        if (strstr(response, "configProvider") != NULL) {
            fprintf(out, "probe_hypr=ok\n");
        } else {
            fprintf(out, "probe_hypr=bad\n");
        }
    }

    fprintf(out, "probe_pid=%ld\n", (long)getpid());
    fprintf(out, "probe_done=1\n");
    fflush(out);

    const char *keep = getenv("PIKES_PROBE_KEEP");
    if (keep && strcmp(keep, "1") == 0) {
        for (;;) {
            pause();
        }
    }
    if (wayland_fd >= 0) close(wayland_fd);
    if (bus_fd >= 0) close(bus_fd);
    if (pulse_fd >= 0) close(pulse_fd);
    if (pipewire_fd >= 0) close(pipewire_fd);
    if (hypr_fd >= 0) close(hypr_fd);
    fclose(out);
    return 0;
}
