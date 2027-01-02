/* Minimal real GTK3 Wayland fixture for the bounded real-application court.
 *
 * Fixed deterministic window-local layout (300x220):
 *   GtkEntry  at (20, 20, 220, 32)
 *   Submit    at (20, 64, 120, 32)
 *   Open Menu at (160, 64, 120, 32) -> real GtkMenu popup below-left
 *   Animate   at (20, 120, 120, 32)
 *   drawing   at (160, 120, 120, 60)
 *
 * The process writes a bounded, newline-escaped state log (`--log PATH`) that
 * the test uses as an independent oracle. No test hooks exist in Pikes for
 * application state; the app is unmodified GTK3 using public APIs only.
 */
#include <gtk/gtk.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static FILE *app_log = NULL;
static GtkWidget *g_entry = NULL;
static GtkWidget *g_drawing = NULL;
static GtkWidget *g_menu = NULL;
static GdkEvent *g_menu_trigger = NULL;
static gboolean g_animating = FALSE;
static guint g_ticks = 0;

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

static gboolean window_map_event(GtkWidget *w, GdkEvent *event, gpointer data) {
    (void)w;
    (void)event;
    (void)data;
    log_line("window-mapped");
    return FALSE;
}

static void entry_changed(GtkEditable *editable, gpointer data) {
    (void)data;
    log_text("entry=", gtk_entry_get_text(GTK_ENTRY(editable)));
}

static void submit_clicked(GtkButton *button, gpointer data) {
    (void)button;
    (void)data;
    log_text("submit=", gtk_entry_get_text(GTK_ENTRY(g_entry)));
}

static gboolean log_menu_geometry_cb(gpointer data) {
    GtkWidget *menu = GTK_WIDGET(data);
    if (!gtk_widget_get_mapped(menu)) {
        return G_SOURCE_REMOVE;
    }
    char buf[384];
    int off = snprintf(buf, sizeof(buf), "menu-geometry w=%d h=%d",
                       gtk_widget_get_allocated_width(menu),
                       gtk_widget_get_allocated_height(menu));
    GList *children = gtk_container_get_children(GTK_CONTAINER(menu));
    int index = 0;
    for (GList *item = children; item; item = item->next, index++) {
        GtkAllocation alloc;
        gtk_widget_get_allocation(GTK_WIDGET(item->data), &alloc);
        off += snprintf(buf + off, sizeof(buf) - (size_t)off, " i%d=%d,%d,%d,%d",
                        index, alloc.x, alloc.y, alloc.width, alloc.height);
    }
    g_list_free(children);
    log_line(buf);
    return G_SOURCE_REMOVE;
}

static gboolean menu_map_event(GtkWidget *widget, GdkEvent *event, gpointer data) {
    (void)event;
    (void)data;
    log_line("menu-mapped");
    gtk_menu_shell_select_first(GTK_MENU_SHELL(widget), TRUE);
    g_timeout_add(60, log_menu_geometry_cb, widget);
    return FALSE;
}

static void menu_item_activate(GtkMenuItem *item, gpointer data) {
    (void)item;
    log_text("menu-activated=", (const char *)data);
}

static void menu_item_select(GtkMenuItem *item, gpointer data) {
    (void)item;
    log_text("menu-selected=", (const char *)data);
}

static void menu_deactivate(GtkMenuShell *shell, gpointer data) {
    (void)shell;
    (void)data;
    log_line("menu-closed");
}

static gboolean open_menu_button_press(GtkWidget *widget, GdkEventButton *event,
                                       gpointer data) {
    (void)widget;
    (void)data;
    if (event->type == GDK_BUTTON_PRESS) {
        if (g_menu_trigger) {
            gdk_event_free(g_menu_trigger);
        }
        g_menu_trigger = gdk_event_copy((GdkEvent *)event);
    }
    return FALSE;
}

static void open_menu_clicked(GtkButton *button, gpointer data) {
    (void)data;
    gtk_widget_show_all(g_menu);
    gtk_menu_popup_at_widget(GTK_MENU(g_menu), GTK_WIDGET(button),
                             GDK_GRAVITY_SOUTH_WEST, GDK_GRAVITY_NORTH_WEST,
                             g_menu_trigger);
}

static gboolean drawing_draw(GtkWidget *widget, cairo_t *cr, gpointer data) {
    (void)data;
    int width = gtk_widget_get_allocated_width(widget);
    int height = gtk_widget_get_allocated_height(widget);
    if (g_animating) {
        double phase = (g_ticks % 2u) ? 1.0 : 0.0;
        cairo_set_source_rgb(cr, 0.10 + 0.75 * phase, 0.20, 0.75 - 0.55 * phase);
    } else {
        cairo_set_source_rgb(cr, 0.20, 0.20, 0.20);
    }
    cairo_rectangle(cr, 0, 0, width, height);
    cairo_fill(cr);
    cairo_set_source_rgb(cr, 0.95, 0.95, 0.95);
    cairo_rectangle(cr, 6, 6, 24 + (int)((g_ticks % 3u) * 14u), 12);
    cairo_fill(cr);
    return TRUE;
}

static gboolean animation_tick(gpointer data) {
    (void)data;
    if (!g_animating) {
        return G_SOURCE_CONTINUE;
    }
    g_ticks++;
    if (g_drawing) {
        gtk_widget_queue_draw(g_drawing);
    }
    if (g_ticks % 10u == 0u) {
        char buf[64];
        snprintf(buf, sizeof(buf), "animation=ticks %u", g_ticks);
        log_line(buf);
    }
    return G_SOURCE_CONTINUE;
}

static void animate_clicked(GtkButton *button, gpointer data) {
    (void)button;
    (void)data;
    g_animating = !g_animating;
    if (g_animating) {
        g_ticks = 0;
        log_line("animation=start");
    } else {
        log_line("animation=stop");
    }
    if (g_drawing) {
        gtk_widget_queue_draw(g_drawing);
    }
}

static void install_css(void) {
    GtkCssProvider *css = gtk_css_provider_new();
    const char *style =
        "menu { padding: 0; margin: 0; border-width: 0; box-shadow: none;"
        " min-width: 140px; background-color: #20384f; color: #ffffff; }\n"
        "menuitem { min-height: 30px; padding: 0; margin: 0; border-width: 0; }\n"
        "menuitem label { padding: 0; margin: 0; }\n";
    gtk_css_provider_load_from_data(css, style, -1, NULL);
    gtk_style_context_add_provider_for_screen(
        gdk_screen_get_default(), GTK_STYLE_PROVIDER(css),
        GTK_STYLE_PROVIDER_PRIORITY_USER);
    g_object_unref(css);
}

int main(int argc, char **argv) {
    const char *log_path = NULL;
    const char *app_id = "pikes-gtk-fixture";
    const char *title = "Pikes GTK Fixture";
    int fullscreen = 0;
    int resizable = 0;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--log") == 0 && i + 1 < argc) {
            log_path = argv[++i];
        } else if (strcmp(argv[i], "--app-id") == 0 && i + 1 < argc) {
            app_id = argv[++i];
        } else if (strcmp(argv[i], "--title") == 0 && i + 1 < argc) {
            title = argv[++i];
        } else if (strcmp(argv[i], "--fullscreen") == 0) {
            fullscreen = 1;
        } else if (strcmp(argv[i], "--resizable") == 0) {
            resizable = 1;
        }
    }
    if (!log_path) {
        fprintf(stderr, "usage: %s --log PATH [--app-id NAME] [--title TEXT]\n", argv[0]);
        return 2;
    }
    app_log = fopen(log_path, "a");
    if (!app_log) {
        perror("fopen --log");
        return 2;
    }
    setvbuf(app_log, NULL, _IOLBF, 0);

    g_set_prgname(app_id);
    gtk_init(&argc, &argv);
    if (gtk_settings_get_default() != NULL) {
        g_object_set(gtk_settings_get_default(), "gtk-cursor-blink", FALSE, NULL);
    }
    install_css();

    GtkWidget *window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_title(GTK_WINDOW(window), title);
    gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
    if (fullscreen) {
        gtk_window_set_resizable(GTK_WINDOW(window), TRUE);
        gtk_window_set_default_size(GTK_WINDOW(window), 300, 220);
    } else {
        gtk_window_set_resizable(GTK_WINDOW(window), resizable ? TRUE : FALSE);
        gtk_window_set_default_size(GTK_WINDOW(window), 300, 220);
        if (!resizable) {
            gtk_widget_set_size_request(window, 300, 220);
        }
    }
    g_signal_connect(window, "destroy", G_CALLBACK(gtk_main_quit), NULL);
    g_signal_connect(window, "map-event", G_CALLBACK(window_map_event), NULL);

    GtkWidget *fixed = gtk_fixed_new();
    gtk_container_add(GTK_CONTAINER(window), fixed);

    g_entry = gtk_entry_new();
    gtk_widget_set_size_request(g_entry, 220, 32);
    gtk_fixed_put(GTK_FIXED(fixed), g_entry, 20, 20);
    g_signal_connect(g_entry, "changed", G_CALLBACK(entry_changed), NULL);

    GtkWidget *submit = gtk_button_new_with_label("Submit");
    gtk_widget_set_size_request(submit, 120, 32);
    gtk_fixed_put(GTK_FIXED(fixed), submit, 20, 64);
    g_signal_connect(submit, "clicked", G_CALLBACK(submit_clicked), NULL);

    GtkWidget *open_menu = gtk_button_new_with_label("Open Menu");
    gtk_widget_set_size_request(open_menu, 120, 32);
    gtk_fixed_put(GTK_FIXED(fixed), open_menu, 160, 64);
    g_signal_connect(open_menu, "button-press-event",
                     G_CALLBACK(open_menu_button_press), NULL);
    g_signal_connect(open_menu, "clicked", G_CALLBACK(open_menu_clicked), NULL);

    GtkWidget *animate = gtk_button_new_with_label("Animate");
    gtk_widget_set_size_request(animate, 120, 32);
    gtk_fixed_put(GTK_FIXED(fixed), animate, 20, 120);
    g_signal_connect(animate, "clicked", G_CALLBACK(animate_clicked), NULL);

    g_drawing = gtk_drawing_area_new();
    gtk_widget_set_size_request(g_drawing, 120, 60);
    gtk_fixed_put(GTK_FIXED(fixed), g_drawing, 160, 120);
    g_signal_connect(g_drawing, "draw", G_CALLBACK(drawing_draw), NULL);

    g_menu = gtk_menu_new();
    static const char *labels[2] = {"Option Alpha", "Option Beta"};
    for (int i = 0; i < 2; i++) {
        GtkWidget *item = gtk_menu_item_new_with_label(labels[i]);
        g_signal_connect(item, "activate", G_CALLBACK(menu_item_activate),
                         (gpointer)labels[i]);
        g_signal_connect(item, "select", G_CALLBACK(menu_item_select),
                         (gpointer)labels[i]);
        gtk_menu_shell_append(GTK_MENU_SHELL(g_menu), item);
    }
    g_signal_connect(g_menu, "map-event", G_CALLBACK(menu_map_event), NULL);
    g_signal_connect(g_menu, "deactivate", G_CALLBACK(menu_deactivate), NULL);

    gtk_widget_show_all(window);
    if (fullscreen) {
        gtk_window_fullscreen(GTK_WINDOW(window));
    }
    g_timeout_add(50, animation_tick, NULL);
    log_line("ready");
    gtk_main();

    if (app_log) {
        fclose(app_log);
    }
    return 0;
}
