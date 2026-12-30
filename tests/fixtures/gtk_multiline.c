/* Minimal real GTK3 multiline text oracle fixture for the bounded courts.
 *
 * GtkTextView with accepts-tab enabled; the process logs the exact text buffer
 * (newline/tab escaped) after every change. Only public GTK3 APIs are used;
 * no test hooks exist in Pikes. The test reads back the application's own log.
 */
#include <gtk/gtk.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static FILE *app_log = NULL;

static void log_line(const char *line) {
    if (!app_log) {
        return;
    }
    fputs(line, app_log);
    fputc('\n', app_log);
    fflush(app_log);
}

static void log_text(const char *prefix, const char *text) {
    if (!app_log) {
        return;
    }
    fputs(prefix, app_log);
    for (const unsigned char *p = (const unsigned char *)text; *p; p++) {
        if (*p == '\n') {
            fputs("\\n", app_log);
        } else if (*p == '\r') {
            fputs("\\r", app_log);
        } else if (*p == '\\') {
            fputs("\\\\", app_log);
        } else if (*p < 0x20 || *p == 0x7f) {
            fprintf(app_log, "\\x%02x", *p);
        } else {
            fputc(*p, app_log);
        }
    }
    fputc('\n', app_log);
    fflush(app_log);
}

static void buffer_changed(GtkTextBuffer *buffer, gpointer data) {
    (void)data;
    GtkTextIter start;
    GtkTextIter end;
    gtk_text_buffer_get_bounds(buffer, &start, &end);
    gchar *text = gtk_text_buffer_get_text(buffer, &start, &end, FALSE);
    log_text("ml=", text ? text : "");
    g_free(text);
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
    app_log = fopen(log_path, "a");
    if (!app_log) {
        perror("fopen --log");
        return 2;
    }
    setvbuf(app_log, NULL, _IOLBF, 0);

    g_set_prgname("pikes-gtk-multiline");
    gtk_init(&argc, &argv);
    if (gtk_settings_get_default() != NULL) {
        g_object_set(gtk_settings_get_default(), "gtk-cursor-blink", FALSE, NULL);
    }

    GtkWidget *window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_title(GTK_WINDOW(window), "Pikes GTK Multiline");
    gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
    gtk_window_set_resizable(GTK_WINDOW(window), FALSE);
    gtk_window_set_default_size(GTK_WINDOW(window), 320, 220);
    gtk_widget_set_size_request(window, 320, 220);
    g_signal_connect(window, "destroy", G_CALLBACK(gtk_main_quit), NULL);

    GtkWidget *view = gtk_text_view_new();
    gtk_text_view_set_accepts_tab(GTK_TEXT_VIEW(view), TRUE);
    gtk_widget_set_size_request(view, 300, 200);
    GtkTextBuffer *buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(view));
    g_signal_connect(buffer, "changed", G_CALLBACK(buffer_changed), NULL);
    gtk_container_add(GTK_CONTAINER(window), view);

    gtk_widget_show_all(window);
    log_line("ready");
    gtk_main();
    if (app_log) {
        fclose(app_log);
    }
    return 0;
}
