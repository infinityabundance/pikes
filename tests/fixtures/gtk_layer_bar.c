/* Minimal real GTK3 + gtk-layer-shell layer-shell bar fixture for the bounded
 * real-application court.
 *
 * Fixed deterministic top bar layout (320x24, namespace "pikes-gtk-layer-bar"):
 *   bar background 0,0,320,24 drawn flat #203040
 *   Menu button    16,0,100,24 flat #2e7d32; clicking opens a real GtkMenu
 *                  via gtk_menu_popup_at_widget with the copied press event.
 *   GtkMenu        item "One" (menu-activated=one)
 *                  item "More" with real GtkMenu submenu:
 *                    "Sub A" (submenu-activated=sub-a)
 *                    "Sub B" (submenu-activated=sub-b)
 *
 * The process writes a bounded, newline-escaped state log (`--log PATH`) that
 * the test uses as an independent oracle. No test hooks exist in Pikes for
 * application state; the app is unmodified GTK3 using public APIs only.
 */
#include <gtk/gtk.h>
#include <gtk-layer-shell.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BAR_NAMESPACE "pikes-gtk-layer-bar"
#define BAR_WIDTH 320
#define BAR_HEIGHT 24
#define BUTTON_X 16
#define BUTTON_Y 0
#define BUTTON_W 100
#define BUTTON_H 24

static FILE *app_log = NULL;
static GtkWidget *g_bar_window = NULL;
static GtkWidget *g_bar_button = NULL;
static GtkWidget *g_menu = NULL;
static GtkWidget *g_submenu = NULL;
static GdkEvent *g_menu_trigger = NULL;
static gboolean g_bar_logged = FALSE;
static gboolean g_bar_mapped = FALSE;
static gboolean g_allocation_logged = FALSE;

typedef struct {
    const char *prefix;
    const char *id;
} ItemLogInfo;

typedef struct {
    GtkWidget *menu;
    const char *prefix;
    gboolean logged;
} MenuGeometryInfo;

static ItemLogInfo g_one_activate = {"menu-activated=", "one"};
static ItemLogInfo g_one_select = {"menu-selected=", "one"};
static ItemLogInfo g_more_activate = {"menu-activated=", "more"};
static ItemLogInfo g_more_select = {"menu-selected=", "more"};
static ItemLogInfo g_sub_a_activate = {"submenu-activated=", "sub-a"};
static ItemLogInfo g_sub_a_select = {"submenu-selected=", "sub-a"};
static ItemLogInfo g_sub_b_activate = {"submenu-activated=", "sub-b"};
static ItemLogInfo g_sub_b_select = {"submenu-selected=", "sub-b"};

static MenuGeometryInfo g_menu_geometry = {NULL, "menu-geometry", FALSE};
static MenuGeometryInfo g_submenu_geometry = {NULL, "submenu-geometry", FALSE};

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

static gboolean bar_draw(GtkWidget *widget, cairo_t *cr, gpointer data) {
    (void)data;
    int width = gtk_widget_get_allocated_width(widget);
    int height = gtk_widget_get_allocated_height(widget);
    /* Flat deterministic bar background #203040 (RGB). */
    cairo_set_source_rgb(cr, 0x20 / 255.0, 0x30 / 255.0, 0x40 / 255.0);
    cairo_rectangle(cr, 0, 0, width, height);
    cairo_fill(cr);
    return TRUE;
}

static gboolean bar_configure_event(GtkWidget *widget, GdkEvent *event, gpointer data) {
    (void)widget;
    (void)data;
    GdkEventConfigure *configure = (GdkEventConfigure *)event;
    if (!g_bar_logged) {
        g_bar_logged = TRUE;
        char buf[128];
        snprintf(buf, sizeof(buf), "bar-configured w=%d h=%d",
                 configure->width, configure->height);
        log_line(buf);
    }
    return FALSE;
}

static gboolean log_bar_allocation_cb(gpointer data) {
    (void)data;
    if (g_allocation_logged || !g_bar_window || !g_bar_button ||
        !gtk_widget_get_mapped(g_bar_window)) {
        return G_SOURCE_REMOVE;
    }
    GtkAllocation bar_alloc;
    GtkAllocation button_alloc;
    gtk_widget_get_allocation(g_bar_window, &bar_alloc);
    gtk_widget_get_allocation(g_bar_button, &button_alloc);
    char buf[192];
    if (!g_bar_logged) {
        g_bar_logged = TRUE;
        snprintf(buf, sizeof(buf), "bar-configured w=%d h=%d",
                 bar_alloc.width, bar_alloc.height);
        log_line(buf);
    }
    snprintf(buf, sizeof(buf), "bar-allocation x=%d y=%d w=%d h=%d",
             bar_alloc.x, bar_alloc.y, bar_alloc.width, bar_alloc.height);
    log_line(buf);
    snprintf(buf, sizeof(buf), "button-allocation x=%d y=%d w=%d h=%d",
             button_alloc.x, button_alloc.y, button_alloc.width,
             button_alloc.height);
    log_line(buf);
    g_allocation_logged = TRUE;
    return G_SOURCE_REMOVE;
}

static gboolean bar_map_event(GtkWidget *widget, GdkEvent *event, gpointer data) {
    (void)widget;
    (void)event;
    (void)data;
    if (!g_bar_mapped) {
        g_bar_mapped = TRUE;
        log_line("bar-mapped");
        g_timeout_add(60, log_bar_allocation_cb, NULL);
    }
    return FALSE;
}

static gboolean log_menu_geometry_cb(gpointer data) {
    MenuGeometryInfo *info = (MenuGeometryInfo *)data;
    if (info->logged || !info->menu || !gtk_widget_get_mapped(info->menu)) {
        return G_SOURCE_REMOVE;
    }
    int menu_w = gtk_widget_get_allocated_width(info->menu);
    int menu_h = gtk_widget_get_allocated_height(info->menu);
    GList *children = gtk_container_get_children(GTK_CONTAINER(info->menu));
    gboolean ready = menu_w > 0 && menu_h > 0;
    for (GList *item = children; item && ready; item = item->next) {
        GtkAllocation alloc;
        gtk_widget_get_allocation(GTK_WIDGET(item->data), &alloc);
        if (alloc.x < 0 || alloc.y < 0 || alloc.width <= 0 || alloc.height <= 0) {
            ready = FALSE;
        }
    }
    if (!ready) {
        g_list_free(children);
        return G_SOURCE_CONTINUE;
    }
    char buf[512];
    int off = snprintf(buf, sizeof(buf), "%s w=%d h=%d", info->prefix,
                       menu_w, menu_h);
    int index = 0;
    for (GList *item = children; item; item = item->next, index++) {
        GtkAllocation alloc;
        gtk_widget_get_allocation(GTK_WIDGET(item->data), &alloc);
        if (off > 0 && off < (int)sizeof(buf)) {
            off += snprintf(buf + off, sizeof(buf) - (size_t)off,
                            " i%d=%d,%d,%d,%d", index, alloc.x, alloc.y,
                            alloc.width, alloc.height);
        }
    }
    g_list_free(children);
    log_line(buf);
    info->logged = TRUE;
    return G_SOURCE_REMOVE;
}

static gboolean menu_map_event(GtkWidget *widget, GdkEvent *event, gpointer data) {
    (void)event;
    (void)data;
    log_line("menu-mapped");
    if (widget == g_menu) {
        gtk_menu_shell_select_first(GTK_MENU_SHELL(widget), TRUE);
        g_menu_geometry.logged = FALSE;
        g_timeout_add(60, log_menu_geometry_cb, &g_menu_geometry);
    }
    return FALSE;
}

static void submenu_mapped(GtkWidget *widget, gpointer data) {
    (void)widget;
    (void)data;
    log_line("submenu-mapped");
    g_submenu_geometry.logged = FALSE;
    g_timeout_add(20, log_menu_geometry_cb, &g_submenu_geometry);
}

static void menu_deactivate(GtkMenuShell *shell, gpointer data) {
    (void)shell;
    (void)data;
    log_line("menu-closed");
}

static void submenu_deactivate(GtkMenuShell *shell, gpointer data) {
    (void)shell;
    (void)data;
    log_line("submenu-closed");
}

static void item_activate(GtkMenuItem *item, gpointer data) {
    (void)item;
    ItemLogInfo *info = (ItemLogInfo *)data;
    log_text(info->prefix, info->id);
}

static void item_select(GtkMenuItem *item, gpointer data) {
    (void)item;
    ItemLogInfo *info = (ItemLogInfo *)data;
    log_text(info->prefix, info->id);
}

static gboolean menu_button_press(GtkWidget *widget, GdkEventButton *event,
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

static void menu_button_clicked(GtkButton *button, gpointer data) {
    (void)data;
    log_line("menu-button-clicked");
    gtk_menu_popup_at_widget(GTK_MENU(g_menu), GTK_WIDGET(button),
                             GDK_GRAVITY_SOUTH_WEST, GDK_GRAVITY_NORTH_WEST,
                             g_menu_trigger);
}

static void install_css(void) {
    GtkCssProvider *css = gtk_css_provider_new();
    const char *style =
        "window, window.background { background-color: #203040;"
        " background-image: none; border-width: 0; border-radius: 0;"
        " box-shadow: none; padding: 0; margin: 0; }\n"
        "button { background-color: #2e7d32; background-image: none;"
        " border-width: 0; border-radius: 0; box-shadow: none; padding: 0;"
        " margin: 0; min-width: 100px; min-height: 24px; color: #ffffff;"
        " text-shadow: none; outline: none; }\n"
        "button:hover, button:active, button:checked, button:focus {"
        " background-color: #2e7d32; background-image: none; border-width: 0;"
        " border-radius: 0; box-shadow: none; outline: none; }\n"
        "menu { padding: 0; margin: 0; border-width: 0; box-shadow: none;"
        " min-width: 140px; background-color: #20384f; color: #ffffff; }\n"
        "menu#pikes-submenu { min-width: 180px; }\n"
        "menuitem { min-height: 30px; padding: 0; margin: 0; border-width: 0; }\n"
        "menuitem label { padding: 0; margin: 0; }\n";
    gtk_css_provider_load_from_data(css, style, -1, NULL);
    gtk_style_context_add_provider_for_screen(
        gdk_screen_get_default(), GTK_STYLE_PROVIDER(css),
        GTK_STYLE_PROVIDER_PRIORITY_USER);
    g_object_unref(css);
}

static GtkWidget *menu_item(const char *label, ItemLogInfo *activate_info,
                            ItemLogInfo *select_info) {
    GtkWidget *item = gtk_menu_item_new_with_label(label);
    g_signal_connect(item, "activate", G_CALLBACK(item_activate), activate_info);
    g_signal_connect(item, "select", G_CALLBACK(item_select), select_info);
    return item;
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

    g_set_prgname("pikes-gtk-layer-bar");
    gtk_init(&argc, &argv);
    install_css();

    GtkWidget *window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    g_bar_window = window;
    gtk_window_set_title(GTK_WINDOW(window), "Pikes GTK Layer Bar");
    gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
    gtk_window_set_resizable(GTK_WINDOW(window), FALSE);
    gtk_window_set_default_size(GTK_WINDOW(window), BAR_WIDTH, BAR_HEIGHT);
    gtk_widget_set_size_request(window, BAR_WIDTH, BAR_HEIGHT);
    gtk_layer_init_for_window(GTK_WINDOW(window));
    gtk_layer_set_namespace(GTK_WINDOW(window), BAR_NAMESPACE);
    gtk_layer_set_layer(GTK_WINDOW(window), GTK_LAYER_SHELL_LAYER_TOP);
    gtk_layer_set_anchor(GTK_WINDOW(window), GTK_LAYER_SHELL_EDGE_TOP, TRUE);
    gtk_layer_set_anchor(GTK_WINDOW(window), GTK_LAYER_SHELL_EDGE_BOTTOM, FALSE);
    gtk_layer_set_anchor(GTK_WINDOW(window), GTK_LAYER_SHELL_EDGE_LEFT, TRUE);
    gtk_layer_set_anchor(GTK_WINDOW(window), GTK_LAYER_SHELL_EDGE_RIGHT, TRUE);
    gtk_layer_set_exclusive_zone(GTK_WINDOW(window), BAR_HEIGHT);
    gtk_layer_set_keyboard_mode(GTK_WINDOW(window),
                                GTK_LAYER_SHELL_KEYBOARD_MODE_ON_DEMAND);
    g_signal_connect(window, "destroy", G_CALLBACK(gtk_main_quit), NULL);
    g_signal_connect(window, "configure-event", G_CALLBACK(bar_configure_event),
                     NULL);
    g_signal_connect(window, "map-event", G_CALLBACK(bar_map_event), NULL);

    GtkWidget *fixed = gtk_fixed_new();
    gtk_container_add(GTK_CONTAINER(window), fixed);

    GtkWidget *bar_area = gtk_drawing_area_new();
    gtk_widget_set_size_request(bar_area, BAR_WIDTH, BAR_HEIGHT);
    gtk_fixed_put(GTK_FIXED(fixed), bar_area, 0, 0);
    g_signal_connect(bar_area, "draw", G_CALLBACK(bar_draw), NULL);

    GtkWidget *menu_button = gtk_button_new_with_label("Menu");
    g_bar_button = menu_button;
    gtk_button_set_relief(GTK_BUTTON(menu_button), GTK_RELIEF_NONE);
    gtk_widget_set_can_focus(menu_button, FALSE);
    gtk_widget_set_size_request(menu_button, BUTTON_W, BUTTON_H);
    gtk_fixed_put(GTK_FIXED(fixed), menu_button, BUTTON_X, BUTTON_Y);
    g_signal_connect(menu_button, "button-press-event",
                     G_CALLBACK(menu_button_press), NULL);
    g_signal_connect(menu_button, "clicked", G_CALLBACK(menu_button_clicked),
                     NULL);

    g_menu = gtk_menu_new();
    gtk_widget_set_name(g_menu, "pikes-menu");
    gtk_widget_set_size_request(g_menu, 140, -1);
    g_menu_geometry.menu = g_menu;
    gtk_menu_shell_append(GTK_MENU_SHELL(g_menu),
                          menu_item("One", &g_one_activate, &g_one_select));
    GtkWidget *more = menu_item("More", &g_more_activate, &g_more_select);

    g_submenu = gtk_menu_new();
    gtk_widget_set_name(g_submenu, "pikes-submenu");
    gtk_widget_set_size_request(g_submenu, 180, -1);
    g_submenu_geometry.menu = g_submenu;
    gtk_menu_shell_append(
        GTK_MENU_SHELL(g_submenu),
        menu_item("Sub A", &g_sub_a_activate, &g_sub_a_select));
    gtk_menu_shell_append(
        GTK_MENU_SHELL(g_submenu),
        menu_item("Sub B", &g_sub_b_activate, &g_sub_b_select));
    gtk_menu_item_set_submenu(GTK_MENU_ITEM(more), g_submenu);
    gtk_menu_shell_append(GTK_MENU_SHELL(g_menu), more);

    g_signal_connect(g_menu, "map-event", G_CALLBACK(menu_map_event), NULL);
    g_signal_connect(g_menu, "deactivate", G_CALLBACK(menu_deactivate), NULL);
    g_signal_connect(g_submenu, "map", G_CALLBACK(submenu_mapped), NULL);
    g_signal_connect(g_submenu, "deactivate", G_CALLBACK(submenu_deactivate),
                     NULL);

    gtk_menu_attach_to_widget(GTK_MENU(g_menu), GTK_WIDGET(menu_button), NULL);
    gtk_widget_show_all(g_menu);
    gtk_widget_show_all(window);
    log_line("ready");
    gtk_main();

    if (g_menu_trigger) {
        gdk_event_free(g_menu_trigger);
    }
    if (app_log) {
        fclose(app_log);
    }
    return 0;
}
