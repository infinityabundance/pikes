/* Minimal real PTY byte-proof fixture for the bounded everyday usability court.
 *
 * Puts its stdin PTY into raw mode (no canonical line editing, no signal
 * generation for Ctrl+C/Ctrl+D, no echo) and appends every received read to a
 * bounded hex log (`--log PATH`) as `RX <hex bytes>` lines, preceded by `READY`.
 * The test concatenates the decoded RX byte stream and asserts the exact bytes
 * the real unmodified foot 1.29 terminal delivers for function keys, arrows,
 * keypad/NumLock and control sequences. No test hooks exist in Pikes.
 */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <termios.h>
#include <unistd.h>

static FILE *g_log = NULL;

static void log_line(const char *tag, const unsigned char *data, ssize_t n) {
    if (!g_log) {
        return;
    }
    fputs(tag, g_log);
    for (ssize_t i = 0; i < n; i++) {
        fprintf(g_log, " %02x", data[i]);
    }
    fputc('\n', g_log);
    fflush(g_log);
}

int main(int argc, char **argv) {
    const char *log_path = NULL;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--log") == 0 && i + 1 < argc) {
            log_path = argv[++i];
        }
    }
    if (!log_path) {
        fprintf(stderr, "usage: %s --log PATH\n", argv[0]);
        return 2;
    }
    g_log = fopen(log_path, "a");
    if (!g_log) {
        perror("fopen --log");
        return 2;
    }
    setvbuf(g_log, NULL, _IOLBF, 0);

    struct termios tio;
    if (tcgetattr(STDIN_FILENO, &tio) == 0) {
        cfmakeraw(&tio);
        (void)tcsetattr(STDIN_FILENO, TCSANOW, &tio);
    }
    log_line("READY", NULL, 0);

    for (;;) {
        unsigned char buf[256];
        ssize_t n = read(STDIN_FILENO, buf, sizeof(buf));
        if (n > 0) {
            log_line("RX", buf, n);
        } else if (n == 0) {
            log_line("EOF", NULL, 0);
            break;
        } else if (errno != EINTR) {
            log_line("ERR", NULL, 0);
            break;
        }
    }
    fclose(g_log);
    return 0;
}
