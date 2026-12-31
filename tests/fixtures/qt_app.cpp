// Minimal real Qt6 (Widgets) Wayland fixture for the bounded real-application
// court. Fixed deterministic window-local layout (300x220):
//   QLineEdit at (20, 20, 220, 32)
//   Submit    at (20, 64, 120, 32)
//   Animate   at (20, 120, 120, 32)
//   swatch    at (160, 120, 120, 60)
//
// The process writes a bounded, newline-escaped state log (`--log PATH`) used
// as an independent test oracle. Only public Qt6 APIs are used.
#include <QApplication>
#include <QByteArray>
#include <QColor>
#include <QLineEdit>
#include <QPalette>
#include <QPushButton>
#include <QString>
#include <QTimer>
#include <QWidget>

#include <cstdio>
#include <cstring>
#include <vector>

static FILE *g_log = NULL;

static void log_line(const QByteArray &line) {
    if (!g_log) {
        return;
    }
    fwrite(line.constData(), 1, static_cast<size_t>(line.size()), g_log);
    fputc('\n', g_log);
    fflush(g_log);
}

static void log_line(const char *line) {
    log_line(QByteArray(line));
}

static QByteArray escape_text(const QByteArray &text) {
    QByteArray out;
    for (char raw : text) {
        unsigned char c = static_cast<unsigned char>(raw);
        if (c == '\n') {
            out.append("\\n");
        } else if (c == '\r') {
            out.append("\\r");
        } else if (c == '\\') {
            out.append("\\\\");
        } else if (c < 0x20 || c == 0x7f) {
            char buf[8];
            std::snprintf(buf, sizeof(buf), "\\x%02x", c);
            out.append(buf);
        } else {
            out.append(raw);
        }
    }
    return out;
}

static void log_text(const char *prefix, const QString &text) {
    QByteArray line(prefix);
    line.append(escape_text(text.toUtf8()));
    log_line(line);
}

int main(int argc, char **argv) {
    const char *log_path = nullptr;
    bool fullscreen = false;
    std::vector<char *> args;
    args.push_back(argv[0]);
    for (int i = 1; i < argc; i++) {
        if (std::strcmp(argv[i], "--log") == 0 && i + 1 < argc) {
            log_path = argv[++i];
        } else if (std::strcmp(argv[i], "--fullscreen") == 0) {
            fullscreen = true;
        } else {
            args.push_back(argv[i]);
        }
    }
    if (!log_path) {
        std::fprintf(stderr, "usage: %s --log PATH\n", argv[0]);
        return 2;
    }
    args.push_back(nullptr);
    g_log = std::fopen(log_path, "a");
    if (!g_log) {
        std::perror("fopen --log");
        return 2;
    }
    std::setvbuf(g_log, nullptr, _IOLBF, 0);

    int qt_argc = static_cast<int>(args.size()) - 1;
    QApplication app(qt_argc, args.data());
    QCoreApplication::setApplicationName(QStringLiteral("pikes-qt-fixture"));
    QGuiApplication::setDesktopFileName(QStringLiteral("pikes-qt-fixture"));
    QApplication::setStyle(QStringLiteral("Fusion"));

    QWidget window;
    window.setWindowFlags(Qt::FramelessWindowHint);
    if (!fullscreen) {
        window.setFixedSize(300, 220);
    }
    window.setWindowTitle(QStringLiteral("Pikes Qt Fixture"));

    auto *edit = new QLineEdit(&window);
    edit->setGeometry(20, 20, 220, 32);

    auto *submit = new QPushButton(QStringLiteral("Submit"), &window);
    submit->setGeometry(20, 64, 120, 32);

    auto *animate = new QPushButton(QStringLiteral("Animate"), &window);
    animate->setGeometry(20, 120, 120, 32);

    auto *swatch = new QWidget(&window);
    swatch->setGeometry(160, 120, 120, 60);
    swatch->setAutoFillBackground(true);
    QPalette initial = swatch->palette();
    initial.setColor(QPalette::Window, QColor(60, 60, 60));
    swatch->setPalette(initial);

    QObject::connect(edit, &QLineEdit::textChanged, [](const QString &text) {
        log_text("qt-entry=", text);
    });
    QObject::connect(submit, &QPushButton::clicked, [edit]() {
        log_text("qt-submit=", edit->text());
    });

    bool animating = false;
    unsigned int ticks = 0;
    QObject::connect(animate, &QPushButton::clicked, [&]() {
        animating = !animating;
        if (animating) {
            ticks = 0;
            log_line("qt-animation=start");
        } else {
            log_line("qt-animation=stop");
        }
        swatch->update();
    });

    QTimer timer;
    QObject::connect(&timer, &QTimer::timeout, [&]() {
        if (!animating) {
            return;
        }
        ticks++;
        QPalette pal = swatch->palette();
        QColor color = (ticks % 2u) ? QColor(200, 50, 50) : QColor(40, 180, 70);
        pal.setColor(QPalette::Window, color);
        swatch->setPalette(pal);
        swatch->update();
        if (ticks % 10u == 0u) {
            QByteArray line("qt-animation=ticks ");
            line.append(QByteArray::number(ticks));
            log_line(line);
        }
    });
    timer.start(50);

    if (fullscreen) {
        window.showFullScreen();
    } else {
        window.show();
    }
    log_line("qt-ready");
    int rc = app.exec();
    if (g_log) {
        std::fclose(g_log);
    }
    return rc;
}
