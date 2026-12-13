// OpenLess Qt6 宿主
//
// 分工：
//   - Rust 侧（openless-linux-web --headless）跑完整后端 + HTTP 命令桥
//     （`/api/invoke`、`/api/events`、静态资源），命令面与 GTK/Tauri 宿主同一套。
//   - 本程序只负责窗口层：主窗口、录音胶囊、问答面板、托盘。
//
// 为什么用 Qt：QtWebEngine 是 Chromium，渲染与 Windows 的 WebView2 同族；
// 同时 Qt 走**原生 Wayland**，能用 LayerShellQt 做贴底/不给键盘/透明的浮层
// （Tauri v3 的 CEF 在 Linux 上强制 X11，这两件事都做不到）。
#include <QApplication>
#include <QFile>
#include <sys/stat.h>
#include <QDir>
#include <QThread>
#include <QLocalServer>
#include <QLocalSocket>
#include <QQuickWindow>
#include <QSGRendererInterface>
#include <QCommandLineParser>
#include <QElapsedTimer>
#include <QVBoxLayout>
#include <QCloseEvent>
#include <cstdlib>
#include <unistd.h>
#include <csignal>
#include <fcntl.h>
#include <sys/file.h>
#include <sys/prctl.h>
#include <QDesktopServices>
#include <QWebEngineUrlScheme>
#include <QWebEngineUrlSchemeHandler>
#include <QWebEngineUrlRequestJob>
#include <QGuiApplication>
#include <QClipboard>
#include <QBuffer>
#include <QSet>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QProcess>
#include <QProcessEnvironment>
#include <QFileInfo>
#include <QCursor>
#include <QScreen>
#include <QTimer>
#include <QUuid>
#include <QUrl>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScript>
#include <QWebEngineScriptCollection>
#include <QWebEngineSettings>
#include <QWebEngineView>
#include <QWindow>
#include <QDebug>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonParseError>
#include <QJsonArray>
#include <QRegion>
#include <QLibrary>
#include <QtGui/qguiapplication_platform.h>
#include <cmath>
#include <functional>
#include <memory>
#include "../../shared/web_host_bridge.h"
#ifdef OPENLESS_LAYER_SHELL_QT6
#include <LayerShellQt/Shell>
#include <LayerShellQt/Window>
#endif

namespace {

/// 把页面控制台输出到宿主日志，白屏时能立刻看出是 JS 错还是加载失败。
class LoggingPage : public QWebEnginePage {
public:
    using QWebEnginePage::QWebEnginePage;
    std::function<void(const QJsonArray &)> inputRegionsChanged;

protected:
    /// 剪贴板通道：页面执行 `alert('openless-copy:<text>')`，这里直接写系统
    /// 剪贴板并吞掉弹框。比自定义协议/fetch 都可靠（没有 CORS 与激活限制）。
    void javaScriptAlert(const QUrl &securityOrigin, const QString &message) override {
        if (securityOrigin.scheme() != QStringLiteral("http") ||
            securityOrigin.host() != url().host() || securityOrigin.port() != url().port() ||
            isExternal(securityOrigin)) return;
        const QString regionPrefix = QStringLiteral("openless-input-regions:");
        if (message.startsWith(regionPrefix)) {
            const auto doc = QJsonDocument::fromJson(message.mid(regionPrefix.size()).toUtf8());
            if (doc.isArray() && inputRegionsChanged) inputRegionsChanged(doc.array());
            return;
        }
        const QString openPrefix = QStringLiteral("openless-open:");
        if (message.startsWith(openPrefix)) {
            const QUrl targetUrl(message.mid(openPrefix.size()).trimmed());
            if (isSafeExternalUrl(targetUrl)) {
                QDesktopServices::openUrl(targetUrl);
                qInfo("external open (alert channel): %s", qPrintable(targetUrl.toString()));
            }
            return;
        }
        const QString prefix = QStringLiteral("openless-copy:");
        if (message.startsWith(prefix)) {
            const QString text = message.mid(prefix.size());
            QGuiApplication::clipboard()->setText(text, QClipboard::Clipboard);
            qInfo("clipboard: %d chars via alert channel", static_cast<int>(text.size()));
            return;
        }
        qInfo("[alert] %s", qPrintable(message));
    }

    void javaScriptConsoleMessage(JavaScriptConsoleMessageLevel level, const QString &message,
                                 int line, const QString &source) override {
        if (level == InfoMessageLevel && !message.contains("openless", Qt::CaseInsensitive)) {
            return;
        }
        qInfo("[page %d] %s (%s:%d)", static_cast<int>(level), qPrintable(message),
              qPrintable(source), line);
    }

    /// 页面里跳到外部站点（例如「发布说明」链接）时交给系统浏览器，
    /// 不在应用内导航走 —— 否则会把整个应用界面替换成网页。
    bool acceptNavigationRequest(const QUrl &url, NavigationType type, bool isMainFrame) override {
        if (isMainFrame && type == NavigationTypeLinkClicked && isExternal(url)) {
            if (isSafeExternalUrl(url)) {
                QDesktopServices::openUrl(url);
            }
            return false;
        }
        return QWebEnginePage::acceptNavigationRequest(url, type, isMainFrame);
    }

public:
    static bool isSafeExternalUrl(const QUrl &url) {
        const QString scheme = url.scheme().toLower();
        return url.isValid() &&
               (scheme == QLatin1String("http") || scheme == QLatin1String("https"));
    }

    /// 本地宿主（127.0.0.1 的静态资源与 /api）之外的都算外部。
    static bool isExternal(const QUrl &url) {
        const QString host = url.host();
        return !(host == QLatin1String("127.0.0.1") || host == QLatin1String("localhost") ||
                 host.isEmpty() || url.scheme() == QLatin1String("data") ||
                 url.scheme() == QLatin1String("blob"));
    }
};

/// `openless:` 自定义协议：页面把文本 POST 过来，宿主直接写系统剪贴板。
///
/// 为什么不走 fcitx5 插件：KWin/wayland 下后台进程（fcitx5）没有输入事件
/// 序列，**无法夺取剪贴板所有权**（插件调用返回 true 但选择区不变，实测）。
/// 而 Qt 窗口是当前焦点客户端，`QClipboard::setText` 是可靠路径。
class ClipboardSchemeHandler : public QWebEngineUrlSchemeHandler {
public:
    explicit ClipboardSchemeHandler(QObject *parent = nullptr)
        : QWebEngineUrlSchemeHandler(parent) {}

    void requestStarted(QWebEngineUrlRequestJob *job) override {
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
        QIODevice *body = job->requestBody();
        const QByteArray payload = body ? body->readAll() : QByteArray();
#else
        // Qt < 6.6 没有 requestBody()：这条协议只用于「把文本交给宿主剪贴板」，
        // 老 Qt 上由页面的 navigator.clipboard shim 直接走 alert 通道，这里返回空。
        const QByteArray payload;
#endif
        const QString text = QString::fromUtf8(payload);
        QGuiApplication::clipboard()->setText(text, QClipboard::Clipboard);
        qInfo("clipboard: %d chars via host", static_cast<int>(text.size()));
        auto *buffer = new QBuffer(job);
        buffer->setData(QByteArrayLiteral("ok"));
        buffer->open(QIODevice::ReadOnly);
        job->reply("text/plain", buffer);
    }
};

enum class Surface { Main, Capsule, Qa, VoiceEdit, Ask };

/// 顶层容器。主窗口关闭时只隐藏，不退出进程（托盘常驻）。
class TopLevelWindow : public QWidget {
public:
    explicit TopLevelWindow(bool closeHides) : closeHides_(closeHides) {}
    std::function<void()> closeRequested;

protected:
    void closeEvent(QCloseEvent *event) override {
        if (closeRequested) {
            event->ignore();
            closeRequested(); // backend cleanup must precede native hide
            return;
        }
        if (closeHides_) {
            hide();
            event->ignore();
            return;
        }
        QWidget::closeEvent(event);
    }

private:
    bool closeHides_;
};

/// OpenLess 的图标：优先主题名 `openless`，其次包内 hicolor 尺寸，最后兜底。
static QIcon openlessIcon() {
    QIcon icon = QIcon::fromTheme("openless");
    if (!icon.isNull()) return icon;
    for (const QString &candidate :
         {QStringLiteral("/usr/share/icons/hicolor/256x256/apps/openless.png"),
          QStringLiteral("/usr/share/icons/hicolor/128x128/apps/openless.png"),
          QStringLiteral("/usr/share/pixmaps/openless.png")}) {
        if (QFileInfo::exists(candidate)) return QIcon(candidate);
    }
    return QIcon::fromTheme("audio-input-microphone");
}

/// 找出当前用户下还活着的后端进程（`openless-linux-web`）。
///
/// 只在「已经确认没有第二个 Qt 宿主在跑」时调用：那种情况下活着的后端只可能是
/// 上次宿主崩溃留下的孤儿（父进程没了，PDEATHSIG 也就无人触发），它占着
/// `openless-web.sock`，会让新后端启动即退出 —— 表现为「点图标起不来」。
/// 一个 webview 窗口。胶囊/问答用 layer-shell，主窗口是普通窗口。
class SurfaceWindow {
public:
    SurfaceWindow(Surface kind, const QString &baseUrl, const QByteArray &sessionToken, QObject *parent);
    ~SurfaceWindow();

    QWebEngineView *view() const { return view_; }
    void load();
    void setVisible(bool visible);
    /// 抬到前台并请求激活（后续实例点图标、托盘「打开」都走这里）。
    void raise();
    void setExpanded(bool expanded);
    void setInputRegions(const QJsonArray &rects);
    void onClose(std::function<void()> callback) {
        static_cast<TopLevelWindow *>(container_)->closeRequested = std::move(callback);
    }
    bool isVisible() const { return visible_; }
    bool isActive() const { return topLevel()->isVisible() && topLevel()->isActiveWindow(); }
    Surface kind() const { return kind_; }

private:
    void applyLayerShell();
    void positionFallbackOverlay();

    Surface kind_;
    QString url_;
    QWebEngineView *view_ = nullptr;
    /// 浮层用普通 QWidget 作顶层窗口，webview 只是子控件。
    /// QWebEngineView 自己作顶层时 LayerShellQt 的 surface 起不来（实测不映射）。
    QWidget *container_ = nullptr;
    QWidget *topLevel() const { return container_ ? container_ : view_; }
    bool visible_ = false;
    bool expanded_ = false;
    bool layerShellActive_ = false;
    int renderRecoveryCount_ = 0;
    QSize compactSize_;
    QSize expandedSize_;
    QJsonArray inputRegions_;
};

SurfaceWindow::SurfaceWindow(Surface kind, const QString &baseUrl, const QByteArray &sessionToken, QObject *parent)
    : kind_(kind), view_(nullptr) {
    view_ = new QWebEngineView();
    auto *page = new LoggingPage(view_);
    page->inputRegionsChanged = [this](const QJsonArray &rects) { setInputRegions(rects); };
    view_->setPage(page);
    // 让页面能用 openless:copy 直接写系统剪贴板。
    static ClipboardSchemeHandler *clipboardHandler = nullptr;
    if (!clipboardHandler) {
        clipboardHandler = new ClipboardSchemeHandler(qApp);
    }
    QWebEngineProfile::defaultProfile()->installUrlSchemeHandler("openless",
                                                                 clipboardHandler);
    container_ = new TopLevelWindow(kind != Surface::Main ? false : true);
    {
        auto *layout = new QVBoxLayout(container_);
        layout->setContentsMargins(0, 0, 0, 0);
        layout->setSpacing(0);
        layout->addWidget(view_);
    }

    auto *settings = view_->settings();
    settings->setAttribute(QWebEngineSettings::JavascriptEnabled, true);
    settings->setAttribute(QWebEngineSettings::LocalContentCanAccessRemoteUrls, true);

    QString windowKind;
    switch (kind) {
        case Surface::Main:
            // 主窗口**不带** `window` 参数：前端用 `!params.get('window')`
            // 判断主窗口（`isMainWindow`），带了就会跳过主窗口的初始化，
            // 包括云同步 UI 桥的安装。
            windowKind.clear();
            container_->setWindowFlags(Qt::Window);
            container_->setWindowTitle("OpenLess");
            container_->resize(1180, 820);
            compactSize_ = QSize(1180, 820);
            break;
        case Surface::Capsule:
            windowKind = "capsule";
            container_->setWindowFlags(Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint |
                                       Qt::Tool | Qt::WindowDoesNotAcceptFocus);
            container_->setAttribute(Qt::WA_ShowWithoutActivating);
            compactSize_ = QSize(460, 228);
            break;
        case Surface::VoiceEdit:
            windowKind = "voice-edit";
            container_->setWindowFlags(Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint |
                                       Qt::Tool | Qt::WindowDoesNotAcceptFocus);
            container_->setAttribute(Qt::WA_ShowWithoutActivating);
            compactSize_ = QSize(680, 520);
            break;
        case Surface::Ask:
            windowKind = "ask";
            // Close through ask_window_hide so transient attachments/references
            // are revoked as well as hiding the native surface.
            container_->setWindowFlags(Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint | Qt::Tool);
            container_->setWindowTitle("OpenLess Ask");
            compactSize_ = QSize(760, 560);
            expandedSize_ = QSize(900, 720);
            break;
        case Surface::Qa:
            windowKind = "qa";
            container_->setWindowFlags(Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint |
                                       Qt::Tool);
            compactSize_ = QSize(480, 80);
            expandedSize_ = QSize(760, 416);
            break;
    }
    // Configure every auxiliary surface before winId()/show(), including voice
    // editing. CSS transparency alone cannot expose an opaque native backing.
    if (kind_ != Surface::Main) {
        container_->setAttribute(Qt::WA_TranslucentBackground, true);
        container_->setAttribute(Qt::WA_NoSystemBackground, true);
        container_->setAutoFillBackground(false);
        container_->setStyleSheet("background: transparent;");
        view_->setAttribute(Qt::WA_TranslucentBackground, true);
        view_->setAutoFillBackground(false);
        view_->setStyleSheet("background: transparent;");
        view_->page()->setBackgroundColor(Qt::transparent);
    }
    container_->resize(compactSize_);
    view_->resize(compactSize_);

    QWebEngineScript script;
    script.setName("openless-host-tag");
    script.setInjectionPoint(QWebEngineScript::DocumentCreation);
    script.setRunsOnSubFrames(false);
    script.setWorldId(QWebEngineScript::MainWorld);
    // Only inject the secret into this backend origin, never diagnostic external pages.
    const auto tokenJson = QJsonDocument(QJsonArray{QString::fromLatin1(sessionToken)}).toJson(QJsonDocument::Compact);
    const auto originJson = QJsonDocument(QJsonArray{baseUrl}).toJson(QJsonDocument::Compact);
    script.setSourceCode(QString("if(location.origin===%1[0])window.__openlessToken=%2[0];")
                             .arg(QString::fromUtf8(originJson), QString::fromUtf8(tokenJson)) +
                         QStringLiteral("window.__openlessHost='qt';window.__openlessEngine='chromium';") +
                         QString::fromUtf8(kOpenlessWebHostScript));
    view_->page()->scripts().insert(script);

    // 排障：OPENLESS_QT_URL_CAPSULE / _QA / _MAIN 可以覆盖某个窗口加载的地址，
    // 用来单独验证透明/定位（例如塞一个纯色测试页）。
    const char *overrideKey = kind == Surface::Main   ? "OPENLESS_QT_URL_MAIN"
                              : kind == Surface::Qa ? "OPENLESS_QT_URL_QA"
                              : kind == Surface::Ask ? "OPENLESS_QT_URL_ASK"
                              : kind == Surface::VoiceEdit ? "OPENLESS_QT_URL_VOICE_EDIT"
                                                    : "OPENLESS_QT_URL_CAPSULE";
    url_ = qEnvironmentVariable(overrideKey);
    if (url_.isEmpty()) {
        url_ = kind == Surface::Ask
                   ? QString("%1/ask-window/index.html?bridge=http").arg(baseUrl)
                   : windowKind.isEmpty()
                   ? QString("%1/index.html?bridge=http").arg(baseUrl)
                   : QString("%1/index.html?bridge=http&window=%2").arg(baseUrl, windowKind);
    }

    QObject::connect(view_, &QWebEngineView::loadFinished, view_, [this](bool ok) {
        qInfo("surface=%d loadFinished=%d", static_cast<int>(kind_), ok ? 1 : 0);
    });
    QObject::connect(view_->page(), &QWebEnginePage::renderProcessTerminated, view_,
                     [this](QWebEnginePage::RenderProcessTerminationStatus status, int code) {
                         qWarning("surface=%d renderProcessTerminated status=%d code=%d",
                                  static_cast<int>(kind_), static_cast<int>(status), code);
                         if (status != QWebEnginePage::NormalTerminationStatus &&
                             renderRecoveryCount_ < 3) {
                             ++renderRecoveryCount_;
                             QTimer::singleShot(500, view_, [this]() { view_->load(QUrl(url_)); });
                         }
                     });
    Q_UNUSED(parent);
}

SurfaceWindow::~SurfaceWindow() {
    // The layout parents the webview to container_; deleting both double-frees it.
    delete container_;
}

void SurfaceWindow::load() {
    if (kind_ != Surface::Main) {
        // layer-shell 必须在**平台窗口创建之前**安装集成：
        // `winId()` 会提前创建平台窗口（xdg-shell 已绑定），所以改用
        // `windowHandle()` —— 只创建 QWindow，真正的 surface 延迟到 show()。
        container_->winId();
        applyLayerShell();
        if (kind_ == Surface::Capsule) setInputRegions(QJsonArray{});
        // LayerShellQt 的集成只在 surface 创建时生效：配置完要 hide + show
        // 让平台 surface 按 layer-shell 重建（否则会报 already has a shell
        // integration，或干脆不显示）。
        // 重建 surface 以应用 layer-shell；随后立刻按当前可见性恢复
        //（否则浮层会在启动时被这一次 show 强行显示出来）。
        if (layerShellActive_) {
            container_->hide();
            container_->show();
            topLevel()->setVisible(visible_);
        }
    }
    view_->load(QUrl(url_));
    qInfo("surface=%d url=%s", static_cast<int>(kind_), qPrintable(url_));
}

void SurfaceWindow::applyLayerShell() {
    auto *window = container_->windowHandle();
    if (!window) return;
    if (!QGuiApplication::platformName().startsWith("wayland")) {
        layerShellActive_ = false;
        positionFallbackOverlay();
        qInfo("surface=%d non-Wayland session; using screen-positioned overlay fallback",
              static_cast<int>(kind_));
        return;
    }
#ifdef OPENLESS_LAYER_SHELL_QT6
    auto *layerWindow = LayerShellQt::Window::get(window);
    if (!layerWindow) {
        layerShellActive_ = false;
        positionFallbackOverlay();
        qInfo("surface=%d layer-shell 不可用；回退普通定位浮层", static_cast<int>(kind_));
        return;
    }
    layerWindow->setLayer(LayerShellQt::Window::LayerOverlay);
    layerWindow->setExclusiveZone(-1);
    if (kind_ == Surface::Capsule || kind_ == Surface::VoiceEdit) {
        layerWindow->setAnchors(LayerShellQt::Window::AnchorBottom);
        layerWindow->setMargins(QMargins(0, 0, 0, 12));
        // 胶囊出现时用户正在别的应用里说话：绝不能抢焦点，
        // 否则 fcitx5 的插入目标会变成我们自己。
        layerWindow->setKeyboardInteractivity(
            LayerShellQt::Window::KeyboardInteractivityNone);
    } else {
        layerWindow->setAnchors(LayerShellQt::Window::AnchorBottom);
        layerWindow->setMargins(QMargins(0, 0, 0, 8));
        // 问答面板要收键盘输入，所以按需给焦点（不是 None）。
        layerWindow->setKeyboardInteractivity(
            LayerShellQt::Window::KeyboardInteractivityOnDemand);
    }
    layerShellActive_ = true;
    qInfo("surface=%d layer-shell 已安装", static_cast<int>(kind_));
#else
    positionFallbackOverlay();
#endif
}

void SurfaceWindow::positionFallbackOverlay() {
    if (kind_ == Surface::Main || layerShellActive_) return;
    QScreen *screen = QGuiApplication::screenAt(QCursor::pos());
    if (!screen) screen = QGuiApplication::primaryScreen();
    if (!screen) return;
    const QRect area = screen->availableGeometry();
    const QSize size = topLevel()->size();
    const int margin = (kind_ == Surface::Qa) ? 8 : 12;
    const int x = area.x() + (area.width() - size.width()) / 2;
    const int y = area.y() + area.height() - size.height() - margin;
    topLevel()->move(x, y);
}

void SurfaceWindow::raise() {
    topLevel()->setWindowIcon(openlessIcon());
    QWidget *window = topLevel();
    window->setVisible(true);
    window->raise();
    window->activateWindow();
}

void SurfaceWindow::setVisible(bool visible) {
    visible_ = visible;
    // 不能拿缓存标志当「已可见」：主窗口关闭时走的是 closeEvent→hide()，
    // 缓存里还是 true，于是托盘点「打开」会因为 `visible_ == true` 直接返回，
    // 窗口再也不出来。以实际可见性为准。
    if (visible == topLevel()->isVisible()) {
        if (visible) {
            topLevel()->raise();
            if (kind_ != Surface::VoiceEdit && kind_ != Surface::Capsule) topLevel()->activateWindow();
        }
        return;
    }
    if (visible) {
        if (!layerShellActive_ && kind_ != Surface::Main) positionFallbackOverlay();
        topLevel()->show();
        if (kind_ == Surface::Capsule) setInputRegions(inputRegions_);
        topLevel()->raise();
        if (kind_ != Surface::VoiceEdit && kind_ != Surface::Capsule) topLevel()->activateWindow();
    } else {
        topLevel()->hide();
    }
}

void SurfaceWindow::setInputRegions(const QJsonArray &rects) {
    if (kind_ != Surface::Capsule) return;
    inputRegions_ = rects;
    QRegion region;
    for (const auto &value : rects) {
        if (!value.isObject() || region.rectCount() >= 128) continue;
        const auto r = value.toObject();
        const double x = r.value("left").toDouble(-1), y = r.value("top").toDouble(-1);
        const double w = r.value("width").toDouble(-1), h = r.value("height").toDouble(-1);
        if (!std::isfinite(x + y + w + h) || w <= 0 || h <= 0) continue;
        const auto bounds = QRectF(x, y, w, h).intersected(QRectF(view_->rect()));
        if (!bounds.isEmpty()) region += bounds.toAlignedRect();
    }
    auto *window = container_->windowHandle();
    if (!window) return;
    if (qEnvironmentVariableIsSet("OPENLESS_INPUT_REGION_TRACE"))
        qInfo("openless inputRects=%d", region.rectCount());
    if (QGuiApplication::platformName().startsWith("wayland")) {
        // QtWayland maps QWindow masks to wl_surface input regions, not pixels.
        // An empty QRegion means "reset to full input", so use an offscreen box.
        window->setMask(region.isEmpty() ? QRegion(-2, -2, 1, 1) : region);
    }
#if QT_CONFIG(xcb)
    else if (auto *native = qApp->nativeInterface<QNativeInterface::QX11Application>()) {
        // QWindow::setMask on X11 also clips visible pixels. ShapeInput changes
        // only hit testing: non-interactive caption/waveform pixels stay visible.
        struct Rect { short x, y; unsigned short width, height; };
        using Shape = void (*)(Display *, unsigned long, int, int, int, Rect *, int, int, int);
        static QLibrary xext(QStringLiteral("Xext"), 6);
        static auto shape = reinterpret_cast<Shape>(xext.resolve("XShapeCombineRectangles"));
        if (shape) {
            QList<Rect> boxes;
            const qreal scale = window->devicePixelRatio();
            for (const QRect &r : region) {
                const int left = std::floor(r.left() * scale), top = std::floor(r.top() * scale);
                const int right = std::ceil((r.x() + r.width()) * scale);
                const int bottom = std::ceil((r.y() + r.height()) * scale);
                boxes.append({short(left), short(top), ushort(right - left), ushort(bottom - top)});
            }
            shape(native->display(), window->winId(), 2 /* ShapeInput */, 0, 0,
                  boxes.data(), boxes.size(), 0 /* ShapeSet */, 0 /* Unsorted */);
            using Flush = int (*)(Display *);
            static QLibrary xlib(QStringLiteral("X11"), 6);
            static auto flush = reinterpret_cast<Flush>(xlib.resolve("XFlush"));
            if (flush) flush(native->display());
        }
    }
#endif
}

void SurfaceWindow::setExpanded(bool expanded) {
    if ((kind_ != Surface::Qa && kind_ != Surface::Ask) || expanded_ == expanded) return;
    expanded_ = expanded;
    topLevel()->resize(expanded ? expandedSize_ : compactSize_);
    view_->resize(expanded ? expandedSize_ : compactSize_);
    if (!layerShellActive_) positionFallbackOverlay();
}

}  // namespace

int main(int argc, char **argv) {
    // 浮层是 layer-shell surface，QQuickWidget（QWebEngineView 内部）默认走
    // GL/RHI 时拿不到合适的 surface。软件渲染后端让 webview 走 raster，
    // 不再依赖 GL surface（代价是动画稍慢，浮层只有几十像素，可接受）。
    // 默认软件渲染：这是 layer-shell 浮层能正常映射的前提（GL/RHI surface
    // 在 layer-shell 下起不来，实测窗口不显示）。代价是动画略慢；
    // 想要 GPU 渲染可用 OPENLESS_QT_GPU=1 关掉（浮层会失效，仅排障用）。
    if (!qEnvironmentVariableIsSet("OPENLESS_QT_GPU")) {
        QQuickWindow::setGraphicsApi(QSGRendererInterface::Software);
    }

    // 自定义协议必须在 QApplication 之前注册。
    {
        QWebEngineUrlScheme scheme(QByteArrayLiteral("openless"));
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
        scheme.setFlags(QWebEngineUrlScheme::FetchApiAllowed |
                        QWebEngineUrlScheme::LocalScheme);
#else
        scheme.setFlags(QWebEngineUrlScheme::LocalScheme);
#endif
        QWebEngineUrlScheme::registerScheme(scheme);
    }

    QApplication app(argc, argv);
    app.setApplicationName("OpenLess");
    app.setApplicationDisplayName("OpenLess");
    // Wayland 的 app_id 取自 desktopFileName（缺省时退回可执行文件名
    // `openless-qt`）；必须在 `openless.desktop` 里能查到，否则任务栏与
    // 窗口装饰只能显示通用的 Wayland 图标。
    app.setDesktopFileName(QStringLiteral("openless"));
    // X11 及不支持按 .desktop 取图标的桌面用它兜底。
    app.setWindowIcon(openlessIcon());
    app.setQuitOnLastWindowClosed(false);
    const bool minimized = app.arguments().contains(QStringLiteral("--minimized"));

    // ── 0. 单实例 ───────────────────────────────────────────────────────────
    // 托盘 / 桌面图标每点一次都会执行一次 `/usr/bin/openless`。这里必须用**原子**
    // 的方式判断谁是首实例：早先用「先 connect，连不上再 listen」有竞态 —— 两个
    // 进程在对方还没 listen 时同时进来，两个都会认为自己 是首实例，于是出现两套
    // 窗口与两个托盘图标（实测发生过）。
    //
    // 现在用 flock 文件锁：拿到锁的是首实例，拿不到的转交给它并退出。
    const QString runtimeDir =
        qEnvironmentVariable("XDG_RUNTIME_DIR", QStringLiteral("/tmp"));
    const QString lockPath = runtimeDir + QStringLiteral("/openless.lock");
    int instanceLock = ::open(QFile::encodeName(lockPath).constData(),
                              O_RDWR | O_CREAT | O_CLOEXEC, 0600);
    bool isPrimary = false;
    if (instanceLock < 0) {
        qCritical("无法创建单实例锁 %s：拒绝多开", qPrintable(lockPath));
        return 1;
    } else if (::flock(instanceLock, LOCK_EX | LOCK_NB) == 0) {
        isPrimary = true;
        // 锁文件永不删除：删掉会让后来者拿到一个新 inode，锁就失效了。
    } else {
        ::close(instanceLock);
        instanceLock = -1;
    }

    // Common endpoint: launching the other frontend raises the existing instance.
    const QString instanceKey = runtimeDir + QStringLiteral("/openless-host.sock");
    if (!isPrimary) {
        if (minimized) return 0;
        // 已有实例：让它抬起窗口，本进程退出。等一小会儿是因为对方的监听
        // socket 可能刚建好（它也要跑完 QApplication 初始化）。
        for (int attempt = 0; attempt < 30; ++attempt) {
            QLocalSocket probe;
            probe.connectToServer(instanceKey);
            if (probe.waitForConnected(200)) {
                probe.write("show\n");
                probe.flush();
                probe.waitForBytesWritten(300);
                break;
            }
            QThread::msleep(100);
        }
        fprintf(stderr, "openless-qt: another instance is running; handing over and exiting\n");
        return 0;
    }
    // 首实例：清掉上次崩溃遗留的 socket，然后自己监听。
    QLocalServer::removeServer(instanceKey);
    auto *instanceServer = new QLocalServer(&app);
    if (!instanceServer->listen(instanceKey)) {
        qWarning("单实例监听失败（%s）：继续启动，可能出现多开",
                 qPrintable(instanceServer->errorString()));
    } else {
        ::chmod(QFile::encodeName(instanceKey).constData(), 0600);
    }
    auto *stopping = new bool(false);
    // ── 1. 拉起 Rust 后端（无头），从 stdout 里读端口 ────────────────────────
    QString baseUrl = qEnvironmentVariable("OPENLESS_HOST_URL");
    QByteArray sessionToken = qgetenv("OPENLESS_HOST_TOKEN");
    QString nativeToken = qEnvironmentVariable("OPENLESS_QT_NATIVE_TOKEN");
    QProcess *backend = nullptr;
    bool desktopMain = false;
    if (baseUrl.isEmpty()) {
        backend = new QProcess(&app);
        backend->setProcessChannelMode(QProcess::MergedChannels);
        // 关键：后端必须无头运行。否则它自己会建 GTK 主窗口和胶囊，
        // 与 Qt 的三个窗口重叠（日志里会出现两份 capsule）。
        QProcessEnvironment backendEnv = QProcessEnvironment::systemEnvironment();
        backendEnv.insert("OPENLESS_HEADLESS", "1");
        backendEnv.remove("OPENLESS_QT_DESKTOP_CONTROL");
        if (qEnvironmentVariable("OPENLESS_DESKTOP_UI", QStringLiteral("egui")) == QStringLiteral("egui")) {
            backendEnv.insert("OPENLESS_QT_DESKTOP_CONTROL", "1");
        }
        nativeToken = QUuid::createUuid().toString(QUuid::WithoutBraces);
        backendEnv.insert("OPENLESS_QT_NATIVE_TOKEN", nativeToken);
        backendEnv.insert("OPENLESS_GUI_EXECUTABLE",
                          qEnvironmentVariable("OPENLESS_LAUNCHER", QCoreApplication::applicationFilePath()));
        backend->setProcessEnvironment(backendEnv);
        // 默认与自身同目录（安装后是 /usr/lib/openless），这样解包试跑也能找到后端。
        QString defaultHost = QCoreApplication::applicationDirPath() + "/openless-linux-web";
        if (!QFileInfo::exists(defaultHost)) {
            defaultHost = QStringLiteral("/usr/lib/openless/openless-linux-web");
        }
        const QString hostBin = qEnvironmentVariable("OPENLESS_HOST_BIN", defaultHost);
        QStringList args;
        // 后端必须随宿主一起退出：宿主被 kill/崩溃后留下的孤儿后端会一直占着
        // `$XDG_RUNTIME_DIR/openless-web.sock`，下一个后端启动时抢不到就立刻退出，
        // 宿主于是等端口等到超时 —— 表现就是「点图标没反应 / 起不来」。
        const pid_t parentPid = ::getpid();
        backend->setChildProcessModifier([parentPid]() {
            prctl(PR_SET_PDEATHSIG, SIGTERM);
            if (::getppid() != parentPid) _exit(1);
        });
        backend->start(hostBin, args);
        if (!backend->waitForStarted(5000)) {
            qCritical("无法启动后端 %s", qPrintable(hostBin));
            return 1;
        }
        QElapsedTimer timer;
        timer.start();
        while (timer.elapsed() < 20000 && baseUrl.isEmpty()) {
            if (backend->state() != QProcess::Running && backend->state() != QProcess::Starting) {
                const QString runtime = QString::fromLocal8Bit(qgetenv("XDG_RUNTIME_DIR"));
                const QString socketPath = runtime.isEmpty()
                    ? QString("/tmp/openless-%1/openless-web.sock").arg(::getuid())
                    : runtime + "/openless/openless-web.sock";
                qCritical("Backend ownership refused or startup failed at %s; existing sessions were not killed or unlinked. Quit the owning session explicitly with openless ctl daemon stop.", qPrintable(socketPath));
                return 1;
            }
            backend->waitForReadyRead(200);
            while (backend->canReadLine()) {
                const auto line = backend->readLine().trimmed();
                if (line == "OPENLESS_DESKTOP_UI=egui") {
                    desktopMain = true;
                    continue;
                }
                if (!line.startsWith("OPENLESS_READY=")) continue;
                const auto fields = line.mid(15).split(' ');
                if (fields.size() != 2 || fields[1].size() != 64) continue;
                bool ok = false;
                const auto port = fields[0].toUShort(&ok);
                if (!ok || port == 0) continue;
                baseUrl = QString("http://127.0.0.1:%1").arg(port);
                sessionToken = fields[1];
                break;
            }
        }
        if (baseUrl.isEmpty()) {
            qCritical("后端 20 秒内没有报告端口");
            return 1;
        }
        qInfo("后端就绪：%s", qPrintable(baseUrl));
        // 后端输出继续转到宿主日志（排障用）。
        QObject::connect(backend, &QProcess::finished, &app,
                         [stopping](int exitCode, QProcess::ExitStatus status) {
                             if (!*stopping) {
                                 qCritical("后端进程意外退出 (code=%d, status=%d)，退出宿主",
                                           exitCode, static_cast<int>(status));
                                 QCoreApplication::exit(exitCode != 0 ? exitCode : 1);
                             }
                         });
    }

    if (sessionToken.isEmpty()) {
        qCritical("Backend session token missing (OPENLESS_HOST_TOKEN is required with OPENLESS_HOST_URL)");
        return 1;
    }

    // 显式启用 layer-shell 集成（Qt 6.5+ 不再必需，但显式声明能避免
    // 平台集成在窗口创建顺序上被 xdg-shell 抢走）。
#ifdef OPENLESS_LAYER_SHELL_QT6
    LayerShellQt::Shell::useLayerShell();
#endif

    // ── 2. 三个窗口 ─────────────────────────────────────────────────────────
    std::unique_ptr<SurfaceWindow> mainWindow;
    SurfaceWindow capsule(Surface::Capsule, baseUrl, sessionToken, &app);
    SurfaceWindow qa(Surface::Qa, baseUrl, sessionToken, &app);
    SurfaceWindow voiceEdit(Surface::VoiceEdit, baseUrl, sessionToken, &app);
    SurfaceWindow ask(Surface::Ask, baseUrl, sessionToken, &app);
    bool webPanelsLoaded = false;
    auto loadWebPanels = [&]() {
        if (webPanelsLoaded) return;
        webPanelsLoaded = true;
        voiceEdit.load();
        ask.load();
        capsule.load();
        qa.load();
    };
    auto showQtMain = [&]() {
        loadWebPanels();
        if (!mainWindow) {
            mainWindow = std::make_unique<SurfaceWindow>(Surface::Main, baseUrl, sessionToken, &app);
            mainWindow->load();
        }
        mainWindow->raise();
    };
    auto showMain = [&]() {
        if (desktopMain && backend && backend->state() == QProcess::Running) {
            const QByteArray request("OPENLESS_DESKTOP_SHOW\n");
            if (backend->write(request) == request.size()) return;
            desktopMain = false;
        }
        showQtMain();
    };
    if (!desktopMain) {
        loadWebPanels();
        mainWindow = std::make_unique<SurfaceWindow>(Surface::Main, baseUrl, sessionToken, &app);
        mainWindow->load();
    }
    // Only the login entry passes --minimized. A manual launch always shows the
    // window: "start minimized" must never make clicking the icon look broken.
    if (qEnvironmentVariableIsSet("OPENLESS_QT_SHOW_MAIN") ||
        (!minimized && !qEnvironmentVariableIsSet("OPENLESS_QT_HIDE_MAIN"))) {
        showMain();
    }
    if (backend) {
        auto consumeBackendOutput = [backend, &desktopMain, showQtMain]() {
            while (backend->canReadLine()) {
                const QByteArray line = backend->readLine().trimmed();
                if (line == "OPENLESS_DESKTOP_FALLBACK") {
                    desktopMain = false;
                    showQtMain();
                } else if (!line.isEmpty() && !line.startsWith("OPENLESS_READY=")) {
                    qInfo("[backend] %s", line.constData());
                }
            }
        };
        QObject::connect(backend, &QProcess::readyRead, &app, consumeBackendOutput);
        consumeBackendOutput();
    }
    if (!desktopMain && qEnvironmentVariableIsSet("OPENLESS_QT_SHOW_CAPSULE")) capsule.setVisible(true);
    if (!desktopMain && qEnvironmentVariableIsSet("OPENLESS_QT_SHOW_QA")) qa.setVisible(true);

    // 后续实例点图标 → 这里抬起已有窗口。事件循环在窗口建好之后才跑，
    // 所以启动期间到达的连接也会在 exec() 之后由这个 handler 收下。
    QObject::connect(instanceServer, &QLocalServer::newConnection, &app,
                     [instanceServer, showMain]() {
        while (QLocalSocket *connection = instanceServer->nextPendingConnection()) {
            QObject::connect(connection, &QLocalSocket::readyRead, connection,
                             [connection, showMain]() {
                                 const QByteArray request = connection->readAll();
                                 if (request.contains("show")) {
                                     fprintf(stderr,
                                             "openless-qt: show request from second instance\n");
                                     showMain();
                                 }
                                 connection->disconnectFromServer();
                             });
            QObject::connect(connection, &QLocalSocket::disconnected, connection,
                             &QLocalSocket::deleteLater);
        }
    });

    // ── 3. 托盘 ─────────────────────────────────────────────────────────────
    // 托盘由 Rust 侧（`linux-web`）注册 StatusNotifierItem：与 macOS/Windows 共用
    // 同一套菜单（显示主窗口 / 输出风格 / 选择麦克风 / 退出）和同一份 8 语言文案。
    // 这里的窗口只负责响应它推来的 `tray:command` 事件。

    // ── 4. 事件：dictation:state 控制胶囊，qa:state 控制问答面板 ────────────
    auto *manager = new QNetworkAccessManager(&app);
    ask.onClose([manager, baseUrl, sessionToken]() {
        QNetworkRequest request(QUrl(baseUrl + "/api/invoke"));
        request.setHeader(QNetworkRequest::ContentTypeHeader, "application/json");
        request.setRawHeader("X-OpenLess-Token", sessionToken);
        auto *reply = manager->post(request, QJsonDocument(QJsonObject{
            {"command", "ask_window_hide"}, {"args", QJsonObject{}}
        }).toJson(QJsonDocument::Compact));
        QObject::connect(reply, &QNetworkReply::finished, reply, &QObject::deleteLater);
        // ask:hide is emitted only after revoke/clear; HTTP failure leaves the
        // surface visible instead of pretending sensitive state was discarded.
    });
    // Native-only focus proof. This secret is never injected into a renderer;
    // DOM focus reports cannot authorize recording or background native writes.
    auto focusSequence = std::make_shared<quint64>(0);
    auto lastAskFocus = std::make_shared<bool>(false);
    auto reportAskFocus = [manager, baseUrl, sessionToken, nativeToken, focusSequence, lastAskFocus, &ask]() {
        if (nativeToken.isEmpty()) return; // external diagnostic hosts stay read-only
        const quint64 sequence=++*focusSequence;
        QString parent;
        QWidget *active=QApplication::activeWindow();
        if (active && QGuiApplication::platformName() == QStringLiteral("xcb"))
            parent=QStringLiteral("x11:%1").arg(static_cast<qulonglong>(active->winId()),0,16);
        // Never use winId() as a Wayland surface ID. Exported xdg-foreign
        // handles may be supplied by an embedding native shell explicitly.
        if (active && QGuiApplication::platformName().startsWith("wayland"))
            parent=qEnvironmentVariable("OPENLESS_EXPORTED_WAYLAND_PARENT");
        QNetworkRequest parentRequest(QUrl(baseUrl + "/api/invoke"));
        parentRequest.setHeader(QNetworkRequest::ContentTypeHeader,"application/json");
        parentRequest.setRawHeader("X-OpenLess-Token",sessionToken);
        const auto contextBody=QJsonDocument(QJsonObject{{"command","set_linux_portal_context"},{"args",QJsonObject{
            {"sequence",static_cast<qint64>(sequence)},{"parent",parent},{"nativeToken",nativeToken}}}}).toJson(QJsonDocument::Compact);
        auto *contextReply=manager->post(parentRequest,contextBody);
        QObject::connect(contextReply,&QNetworkReply::finished,contextReply,&QObject::deleteLater);
        const bool focused = ask.isActive();
        if (!focused && !*lastAskFocus) return; // no idle HTTP traffic while hidden
        *lastAskFocus = focused;
        QNetworkRequest request(QUrl(baseUrl + "/api/invoke"));
        request.setHeader(QNetworkRequest::ContentTypeHeader, "application/json");
        request.setRawHeader("X-OpenLess-Token", sessionToken);
        const auto body = QJsonDocument(QJsonObject{
            {"command", "ask_native_focus"}, {"args", QJsonObject{
                {"sequence", static_cast<qint64>(sequence)},
                {"focused", focused}, {"nativeToken", nativeToken}}}}).toJson(QJsonDocument::Compact);
        auto *reply = manager->post(request, body);
        QObject::connect(reply, &QNetworkReply::finished, reply, &QObject::deleteLater);
    };
    QObject::connect(&app, &QGuiApplication::focusWindowChanged, &app,
                     [reportAskFocus](QWindow *) { reportAskFocus(); });
    auto *focusHeartbeat = new QTimer(&app);
    QObject::connect(focusHeartbeat, &QTimer::timeout, &app, reportAskFocus);
    focusHeartbeat->start(500);
    auto *buffer = new QByteArray();
    auto *capsuleHideTimer = new QTimer(&app);
    capsuleHideTimer->setSingleShot(true);
    QObject::connect(capsuleHideTimer, &QTimer::timeout, [&capsule]() {
        capsule.setVisible(false);
    });
    auto handleEventFrame = [showMain, &desktopMain, &capsule, &qa, &voiceEdit, &ask, capsuleHideTimer](const QByteArray &frame) {
        for (const QByteArray &line : frame.split('\n')) {
            if (!line.startsWith("data: ")) continue;
            QJsonParseError error{};
            const auto document = QJsonDocument::fromJson(line.mid(6), &error);
            if (error.error != QJsonParseError::NoError || !document.isObject()) continue;
            const auto object = document.object();
            const QString name = object.value("name").toString();
            const QString payload = object.value("payload").toString();
            if (qEnvironmentVariableIsSet("OPENLESS_INPUT_REGION_TRACE"))
                qInfo("host event=%s", qPrintable(name));
            // The backend owns auxiliary windows while the native renderer is active.
            // Keep the tray, external links, restarts and main-window activation in Qt.
            if (desktopMain && name != "host:action" && name != "tray:command") continue;
            const auto inner = QJsonDocument::fromJson(payload.toUtf8()).object();
            if (name == "dictation:state") {
                const QString phase = inner.value("phase").toString();
                static const QSet<QString> activePhases = {
                    QStringLiteral("starting"), QStringLiteral("recording"),
                    QStringLiteral("transcribing"), QStringLiteral("polishing"),
                    QStringLiteral("inserting")};
                const bool active = activePhases.contains(phase);
                if (active) capsuleHideTimer->stop();
                capsule.setVisible(active);
            } else if (name == "host:action") {
                const QString action = inner.value("action").toString();
                if (desktopMain && (action == "showQa" || action == "hideQa")) continue;
                if (action == "showQa") {
                    qa.setVisible(true);
                } else if (action == "hideQa") {
                    qa.setVisible(false);
                } else if (action == "showMain") {
                    showMain();
                } else if (action == "openUrl") {
                    const QUrl targetUrl(inner.value("url").toString().trimmed());
                    if (LoggingPage::isSafeExternalUrl(targetUrl)) {
                        QDesktopServices::openUrl(targetUrl);
                    }
                } else if (action == "restart") {
                    QCoreApplication::instance()->setProperty("openlessRestart", true);
                    QCoreApplication::exit(0);
                }
            } else if (name == "ask:voice-state") {
                if (inner.value("active").toBool()) {
                    capsuleHideTimer->stop();
                    capsule.setVisible(true);
                } else {
                    capsuleHideTimer->start(2500);
                }
            } else if (name == "ask:show") {
                ask.setVisible(true);
            } else if (name == "ask:hide") {
                ask.setVisible(false);
            } else if (name == "ask:expand") {
                ask.setExpanded(true);
            } else if (name == "system:session-state" && inner.value("blocked").toBool()) {
                ask.setVisible(false);
                voiceEdit.setVisible(false);
                qa.setVisible(false);
                capsule.setVisible(false);
            } else if (name == "voice-edit:show") {
                voiceEdit.setVisible(true);
            } else if (name == "voice-edit:hide") {
                voiceEdit.setVisible(false);
            } else if (name == "selection-polish-preview:shown") {
                qa.setVisible(true);
            } else if (name == "tray:command") {
                if (payload.contains("quit")) {
                    QCoreApplication::exit(0);
                } else if (payload.contains("show")) {
                    showMain();
                }
            } else if (name == "selection:state") {
                const QString phase = inner.value("state").toString();
                const bool active = phase == "polishing" || phase == "transcribing";
                const bool terminal =
                    phase == "done" || phase == "replaced" || phase == "applied" ||
                    phase == "noSelection" || phase == "cancelled" || phase == "failed" ||
                    phase == "error";
                if (active) {
                    capsuleHideTimer->stop();
                    capsule.setVisible(true);
                } else if (terminal) {
                    capsuleHideTimer->start(2500);
                }
            } else if (name == "qa:state") {
                const QString kind = inner.value("kind").toString();
                qInfo("qa:state kind=%s", qPrintable(kind));
                const bool idle = kind.isEmpty() || kind == "idle";
                const bool panelOpen = inner.value("panelOpen").toBool();
                qa.setVisible(panelOpen || !idle);
                const bool expanded = panelOpen || kind == "recording" || kind == "thinking" || kind == "answer" ||
                                      kind == "answerDelta" || kind == "awaitingApproval";
                qa.setExpanded(expanded);
            }
        }
    };
    auto connectEvents = std::make_shared<std::function<void()>>();
    *connectEvents = [&app, manager, baseUrl, sessionToken, buffer, stopping, handleEventFrame, connectEvents]() {
        if (*stopping) return;
        buffer->clear();
        QNetworkRequest request(QUrl(baseUrl + "/api/events"));
        request.setRawHeader("X-OpenLess-Token", sessionToken);
        QNetworkReply *reply = manager->get(request);
        QObject::connect(reply, &QNetworkReply::readyRead, &app, [reply, buffer, handleEventFrame]() {
            buffer->append(reply->readAll());
            if (buffer->size() > 8 * 1024 * 1024) {
                reply->abort();
                return;
            }
            int index;
            while ((index = buffer->indexOf("\n\n")) >= 0) {
                const QByteArray frame = buffer->left(index);
                buffer->remove(0, index + 2);
                handleEventFrame(frame);
            }
        });
        QObject::connect(reply, &QNetworkReply::finished, &app, [reply, stopping, connectEvents]() {
            reply->deleteLater();
            if (!*stopping) {
                QTimer::singleShot(1000, qApp, [connectEvents]() { (*connectEvents)(); });
            }
        });
    };
    (*connectEvents)();

    QObject::connect(&app, &QApplication::aboutToQuit, [&app, backend, instanceServer, instanceKey, instanceLock, stopping]() {
        *stopping = true;
        if (backend && backend->state() != QProcess::NotRunning) {
            backend->terminate();
            if (!backend->waitForFinished(12000)) {
                backend->kill();
                backend->waitForFinished(2000);
            }
        }
        instanceServer->close();
        QLocalServer::removeServer(instanceKey);
        if (app.property("openlessRestart").toBool()) {
            if (instanceLock >= 0) ::close(instanceLock);
            QProcess::startDetached(QCoreApplication::applicationFilePath(), {});
        }
        // WebEngine's shutdown hook can block before exec() returns. All owned
        // processes are now reaped, so exit here instead of entering that hook.
        std::_Exit(0);
    });

    const int exitCode = app.exec();
    // QtWebEngine 的析构在退出阶段会偶发 SIGSEGV（coredumpctl 里
    // openless-qt 的崩溃全在 __libc_start_main 收尾），表现为「退出时提示程序
    // 崩溃」。这里先收掉后端子进程，然后跳过整个析构链直接退出。
    if (backend && backend->state() != QProcess::NotRunning) {
        backend->terminate();
        backend->waitForFinished(12000);
    }
    if (backend && backend->state() != QProcess::NotRunning) {
        backend->kill();
        backend->waitForFinished(2000);
    }
    if (app.property("openlessRestart").toBool()) {
        instanceServer->close();
        QLocalServer::removeServer(instanceKey);
        if (instanceLock >= 0) ::close(instanceLock);
        QProcess::startDetached(QCoreApplication::applicationFilePath(), {});
    }
    std::_Exit(exitCode);
}
