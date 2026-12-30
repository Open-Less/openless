// Exercise the real plugin entry points with two in-process native input
// contexts. No display, user keyboard, clipboard contents or DBus service is
// required; only the input-context boundary is replaced by a recording client.
// The compositor-side primary-selection probe is injected the same way (see
// OpenLessInputTargetContract::setPrimaryReader), so the assertions never depend
// on the desktop's current selection.
#include "openless.cpp"
#include <cassert>
#include <filesystem>
#include <unistd.h>

using PrimarySelectionStatus = openless_selection::PrimarySelectionStatus;

namespace {
openless_selection::PrimarySelectionSnapshot primarySnapshot(
    PrimarySelectionStatus status, std::string text = std::string(),
    std::string detail = std::string()) {
    openless_selection::PrimarySelectionSnapshot snapshot;
    snapshot.status = status;
    snapshot.text = std::move(text);
    snapshot.detail = std::move(detail);
    return snapshot;
}
} // namespace

class RecordingInputContext final : public fcitx::InputContext {
public:
    explicit RecordingInputContext(fcitx::InputContextManager &manager, const char *program = "openless-contract")
        : InputContext(manager, program) { created(); }
    ~RecordingInputContext() override { destroy(); }
    const char *frontend() const override { return "contract"; }
    std::vector<std::string> committed;
    std::function<void()> onCommit;
    unsigned forwarded = 0;
protected:
    void commitStringImpl(const std::string &text) override {
        committed.push_back(text);
        if (auto callback = std::exchange(onCommit, nullptr)) callback();
    }
    void deleteSurroundingTextImpl(int, unsigned int) override {}
    void forwardKeyImpl(const fcitx::ForwardKeyEvent &) override { ++forwarded; }
    void updatePreeditImpl() override { previews.push_back(inputPanel().clientPreedit().toString()); }
public:
    std::vector<std::string> previews;
};

namespace fcitx {
struct OpenLessInputTargetContract {
    static void select(OpenLess &plugin, InputContext &context) { plugin.selectionIc_ = &context; }
    static void type(OpenLess &plugin, InputContext &context) { plugin.savedIc_ = &context; }
    static void expireDetached(OpenLess &plugin, const std::string &ticket) {
        plugin.detachedLocal_.at(ticket) = std::chrono::steady_clock::now() - std::chrono::seconds(1);
    }
    static void setPrimaryReader(
        OpenLess &plugin,
        openless_selection::PrimarySelectionSnapshot snapshot) {
        plugin.primarySelectionReader_ =
            [snapshot = std::move(snapshot)]() { return snapshot; };
    }
    /// 注入 clipboard addon 缓存的内容（只影响“探针不可用”时的最后一级兜底）。
    static void setSelectionCacheReader(OpenLess &plugin, std::string text) {
        plugin.selectionCacheReader_ = [text = std::move(text)]() { return text; };
    }
};
}

int main() {
    assert(!fcitx::OpenLess::syntheticCopyAllowed("gedit", nullptr));
    assert(!fcitx::OpenLess::syntheticCopyAllowed("gedit", "0"));
    assert(!fcitx::OpenLess::syntheticCopyAllowed("gedit", "true"));
    assert(fcitx::OpenLess::syntheticCopyAllowed("gedit", "1"));
    assert(!fcitx::OpenLess::syntheticCopyAllowed("", "1"));
    for (const auto *program : {"konsole", "org.gnome.Terminal", "Alacritty",
                                "/usr/bin/st", "org.wezfurlong.wezterm", "foot",
                                "KGX", "org.keepassxc.KeePassXC"}) {
        assert(!fcitx::OpenLess::syntheticCopyAllowed(program, "1"));
    }
    const auto config = std::filesystem::temp_directory_path() /
        ("openless-fcitx-contract-" + std::to_string(getpid()));
    std::filesystem::create_directory(config);
    setenv("XDG_CONFIG_HOME", config.c_str(), 1);
    {
        char name[] = "openless-contract";
        char disabled[] = "--disable=all";
        char *arguments[] = {name, disabled, nullptr};
        fcitx::Instance instance(2, arguments);
        instance.initialize();
        fcitx::OpenLess plugin(&instance);
        { fcitx::RawConfig malformed; malformed.setValueByPath("TriggerRawSym","not-a-number");
          malformed.setValueByPath("StylePackHotkeyCount","999999999999999999999999");
          fcitx::safeSaveAsIni(malformed,"conf/openless.conf"); plugin.reloadConfig(); }
        assert(plugin.copySelectionFromClient("gedit").empty());
        // 选区读取只走 fcitx5 clipboard addon 的 PRIMARY（见 captureSelectionTarget
        // 的注释）。契约用例不接触真实剪贴板，用注入值代替 addon 的返回。
        fcitx::OpenLessInputTargetContract::setSelectionCacheReader(plugin, "foo");
        RecordingInputContext first(instance.inputContextManager());
        fcitx::OpenLessInputTargetContract::select(plugin, first);
        first.surroundingText().setText("foo foo", 3, 0);
        assert(plugin.captureSelectionTarget("selection") == "foo");
        // Identical text at a different position is a different selection.
        // Comparing only the selected string would corrupt the wrong range.
        first.surroundingText().setCursor(7, 4);
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        assert(first.committed.empty());
        first.surroundingText().setCursor(3, 3);
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        // Changing unselected context or invalidating the native snapshot must
        // also invalidate Apply, even while PRIMARY still contains "foo".
        first.surroundingText().setText("foo bar", 3, 0);
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        first.surroundingText().invalidate();
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        first.surroundingText().setText("foo foo", 3, 0);
        // The QA -> preview handoff moves the captured values, never the live
        // SurroundingText object. The old ticket must become unusable.
        assert(plugin.rekeySelectionTarget("selection", "preview"));
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        assert(plugin.applySelectionTarget("preview", "foo", "replacement"));
        assert(first.committed == std::vector<std::string>{"replacement"});
        // A client reports its new surrounding text after commit. Undo still
        // uses the captured offsets after the ticket has been transferred.
        first.surroundingText().setText("replacement foo", 11, 11);
        assert(plugin.revertSelectionTarget("preview"));
        assert(first.committed.back() == "foo");
        assert(!plugin.revertSelectionTarget("preview"));

        RecordingInputContext second(instance.inputContextManager());
        fcitx::OpenLessInputTargetContract::type(plugin, first);
        first.focusIn();
        assert(plugin.captureDictationTarget("dictation"));
        fcitx::OpenLessInputTargetContract::type(plugin, second);
        first.onCommit = [&] {
            assert(!plugin.commitDictationTarget("dictation", "reentrant"));
            assert(!plugin.commitOriginalDictationTarget("dictation", "mixed"));
            assert(!plugin.commitLocalDictationTarget("dictation", "mixed"));
        };
        assert(plugin.commitDictationTarget("dictation", "original target"));
        assert(!first.onCommit && first.committed.back() == "original target");
        assert(second.committed.empty());
        assert(!plugin.commitDictationTarget("dictation", "late write"));
        assert(!plugin.cancelDictationTarget("dictation")); // consumed before dispatch
        assert(!plugin.captureDictationTarget("dictation"));
        // A captured dictation target remains bound to its original native input
        // context while another context owns focus. The surrounding snapshot and
        // destruction event are the write-admission checks.
        first.surroundingText().setText("", 0, 0);
        first.focusIn();
        assert(plugin.captureFocusedDictationTarget("cross-focus"));
        first.focusOut();
        second.focusIn();
        assert(plugin.commitDictationTarget("cross-focus", "after-cross-focus"));
        assert(first.committed.back() == "after-cross-focus");
        assert(second.committed.empty());
        assert(!plugin.commitDictationTarget("cross-focus", "duplicate"));
        second.focusOut();
        first.focusIn();
        assert(plugin.captureFocusedDictationTarget("stale-focus"));
        first.focusOut(); first.focusIn();
        // A frontend may reuse the same context for another empty field.
        const auto writesBeforeRefocus = first.committed.size();
        assert(!plugin.commitOriginalDictationTarget("stale-focus", "interrupted"));
        assert(!plugin.commitDictationTarget("stale-focus", "after-switch-back"));
        first.focusOut(); second.focusIn();
        assert(!plugin.commitDictationTarget("stale-focus", "after-another-blur"));
        assert(first.committed.size() == writesBeforeRefocus && second.committed.empty());
        second.focusOut(); first.focusIn();
        // Local final dictation follows the unique caret, even between two
        // contexts with identical program names; the old API above does not.
        {
            RecordingInputContext editor(instance.inputContextManager());
            RecordingInputContext terminal(instance.inputContextManager(), "ghostty");
            const auto prior = first.committed.size();
            assert(plugin.captureFocusedDictationTarget("follow"));
            first.focusOut(); editor.focusIn();
            editor.surroundingText().setText("abc", 2, 2);
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
            assert(!plugin.commitOriginalDictationTarget("follow", "must not redirect"));
            assert(!plugin.updateOriginalDictationPreedit("follow", "must not redirect"));
            assert(!plugin.updateDictationPreedit("follow", "must not redirect"));
            assert(editor.previews.empty());
            assert(plugin.commitLocalDictationTarget("follow", "new field"));
            assert(!plugin.commitLocalDictationTarget("follow", "duplicate"));
            assert(!plugin.commitDictationTarget("follow", "mixed duplicate"));
            editor.surroundingText().setCursor(1, 1);
            assert(plugin.captureFocusedDictationTarget("caret"));
            assert(plugin.updateOriginalDictationPreedit("caret", "draft"));
            editor.surroundingText().setCursor(2, 2);
            editor.updateSurroundingText();
            assert(editor.inputPanel().clientPreedit().empty() && editor.previews.back().empty());
            assert(!plugin.updateOriginalDictationPreedit("caret", "stale"));
            assert(!plugin.commitOriginalDictationTarget("caret", "moved"));
            assert(editor.committed == std::vector<std::string>{"new field"});
            // The same ticket may still explicitly follow the live caret.
            assert(plugin.updateDictationPreedit("caret", "following"));
            editor.surroundingText().setCursor(3, 3);
            editor.updateSurroundingText();
            assert(editor.inputPanel().clientPreedit().toString() == "following");
            assert(plugin.updateDictationPreedit("caret", "moved"));
            assert(plugin.commitLocalDictationTarget("caret", "moved"));
            assert(plugin.captureFocusedDictationTarget("edited"));
            editor.surroundingText().setText("abcd", 4, 4);
            assert(plugin.commitLocalDictationTarget("edited", "updated"));
            assert(plugin.captureFocusedDictationTarget("protected"));
            editor.surroundingText().setCursor(4, 1);
            assert(!plugin.commitLocalDictationTarget("protected", "selection"));
            editor.focusOut();
            assert(!plugin.commitLocalDictationTarget("protected", "unfocused"));
            first.focusIn();
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Sensitive);
            assert(!plugin.commitLocalDictationTarget("protected", "old sensitive"));
            editor.setCapabilityFlags(fcitx::CapabilityFlags{});
            first.setCapabilityFlags(fcitx::CapabilityFlag::Password);
            assert(!plugin.commitLocalDictationTarget("protected", "new sensitive"));
            first.setCapabilityFlags(fcitx::CapabilityFlags{});
            first.focusOut(); terminal.focusIn();
            terminal.surroundingText().setText("", 0, 0);
            assert(!plugin.commitLocalDictationTarget("protected", "terminal"));
            assert(plugin.captureFocusedDictationTarget("terminal-source"));
            terminal.focusOut(); first.focusIn();
            assert(!plugin.commitLocalDictationTarget("terminal-source", "from terminal"));
            assert(first.committed.size() == prior && terminal.committed.empty());
            assert((editor.committed == std::vector<std::string>{"new field", "moved", "updated"}));
        }
        first.focusOut();
        {
            // Two independent focus groups, even with identical programs and
            // documents. B may overlap A without taking A's focus away.
            RecordingInputContext a(instance.inputContextManager(), "editor");
            RecordingInputContext b(instance.inputContextManager(), "editor");
            for (auto *ic : {&a, &b}) {
                ic->setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
                ic->surroundingText().setText("abc", 1, 1);
            }
            a.focusIn();
            assert(plugin.captureFocusedDictationTarget("unrelated-blur"));
            assert(plugin.updateOriginalDictationPreedit("unrelated-blur", "first"));
            for (int i = 0; i < 20; ++i) {
                b.focusIn();
                assert(a.hasFocus() && b.hasFocus());
                assert(a.inputPanel().clientPreedit().empty());
                assert(!plugin.updateOriginalDictationPreedit("unrelated-blur", "ambiguous"));
                if (!i) {
                    assert(!plugin.commitOriginalDictationTarget("unrelated-blur", "ambiguous"));
                    assert(!plugin.commitLocalDictationTarget("unrelated-blur", "ambiguous"));
                }
                b.focusOut();
            }
            assert(plugin.updateOriginalDictationPreedit("unrelated-blur", "resumed"));
            assert(plugin.commitOriginalDictationTarget("unrelated-blur", "once"));
            assert(!plugin.commitDictationTarget("unrelated-blur", "twice"));
            assert(plugin.captureFocusedDictationTarget("real-loss"));
            a.focusOut(); b.focusIn();
            assert(!plugin.updateDictationPreedit("real-loss", "other window"));
            assert(!plugin.commitOriginalDictationTarget("real-loss", "other window"));
            b.focusOut(); a.focusIn(); b.focusIn(); b.focusOut();
            assert(!plugin.updateOriginalDictationPreedit("real-loss", "revived"));
            assert(!plugin.commitOriginalDictationTarget("real-loss", "revived"));
            assert(plugin.captureFocusedDictationTarget("changed-during-blur"));
            b.focusIn(); a.surroundingText().setText("xyz", 1, 1); b.focusOut();
            a.surroundingText().setText("abc", 1, 1);
            assert(!plugin.commitOriginalDictationTarget("changed-during-blur", "restored"));
            assert(plugin.captureFocusedDictationTarget("changed-after-blur"));
            b.focusIn(); b.focusOut(); a.surroundingText().setCursor(2, 2);
            assert(!plugin.commitOriginalDictationTarget("changed-after-blur", "moved"));
            a.surroundingText().setCursor(2, 1);
            assert(plugin.captureFocusedDictationTarget("selected-blur"));
            b.focusIn(); b.focusOut();
            assert(!plugin.commitOriginalDictationTarget("selected-blur", "replace"));
            a.surroundingText().invalidate();
            assert(plugin.captureFocusedDictationTarget("no-snapshot-blur"));
            b.focusIn(); b.focusOut();
            assert(!plugin.updateDictationPreedit("no-snapshot-blur", "unproven"));
            assert(!plugin.commitOriginalDictationTarget("no-snapshot-blur", "unproven"));
            a.surroundingText().setText("abc", 1, 1);
            assert(!plugin.updateDictationPreedit("no-snapshot-blur", "late snapshot"));
            a.focusOut();
            {
                RecordingInputContext rebuilt(instance.inputContextManager(), "editor");
                rebuilt.focusIn();
                rebuilt.surroundingText().setText("abc", 1, 1);
                assert(plugin.captureFocusedDictationTarget("detached-expiry"));
            }
            b.focusIn();
            assert(!plugin.commitOriginalDictationTarget("detached-expiry", "destroyed"));
            fcitx::OpenLessInputTargetContract::expireDetached(plugin, "detached-expiry");
            assert(!plugin.commitLocalDictationTarget("detached-expiry", "expired"));
            assert(a.committed == std::vector<std::string>{"once"});
            assert(b.committed.empty() && b.previews.empty());
        }
        {
            RecordingInputContext editor(instance.inputContextManager());
            editor.focusIn();
            editor.surroundingText().setText("abc", 1, 1);
            assert(plugin.captureFocusedDictationTarget("inline"));
            assert(!plugin.updateDictationPreedit("inline", "unsupported"));
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
            auto &panel = editor.inputPanel();
            assert(plugin.updateDictationPreedit("inline", "中"));
            assert(plugin.updateDictationPreedit("inline", "中文"));
            assert((editor.previews == std::vector<std::string>{"中", "中文"}));
            assert(panel.clientPreedit().cursor() == 6 && panel.clientPreedit().toStringForCommit().empty());
            assert(plugin.captureFocusedDictationTarget("rival"));
            assert(!plugin.updateDictationPreedit("rival", "other"));
            assert(plugin.cancelDictationTarget("rival"));
            assert(panel.clientPreedit().toString() == "中文");
            assert(plugin.updateDictationPreedit("inline", ""));
            assert(panel.clientPreedit().empty() && editor.previews.back().empty());
            assert(plugin.updateDictationPreedit("inline", "partial"));
            editor.focusOut();
            assert(panel.clientPreedit().empty() && editor.committed.empty());
            editor.focusIn();
            assert(plugin.updateDictationPreedit("inline", "partial"));
            editor.surroundingText().setCursor(2, 1);
            editor.updateSurroundingText();
            assert(panel.clientPreedit().empty());
            assert(!plugin.updateDictationPreedit("inline", "selection"));
            editor.surroundingText().setCursor(2, 2);
            panel.setPreedit(fcitx::Text("ime"));
            assert(!plugin.updateDictationPreedit("inline", "busy"));
            panel.setPreedit(fcitx::Text{});
            assert(plugin.updateDictationPreedit("inline", "partial"));
            panel.setClientPreedit(fcitx::Text("partial")); // identical bytes, different owner
            assert(!plugin.updateDictationPreedit("inline", "overwrite"));
            assert(!plugin.commitLocalDictationTarget("inline", "busy"));
            assert(panel.clientPreedit().toString() == "partial");
            panel.setClientPreedit(fcitx::Text{});
            assert(plugin.updateDictationPreedit("inline", "partial"));
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Password);
            assert(panel.clientPreedit().empty());
            assert(!plugin.updateDictationPreedit("inline", "sensitive"));
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
            assert(plugin.updateDictationPreedit("inline", "partial"));
            assert(plugin.cancelDictationTarget("inline"));
            assert(!plugin.captureFocusedDictationTarget("inline"));
            assert(!plugin.updateDictationPreedit("inline", "late"));
            assert(panel.clientPreedit().empty() && editor.committed.empty());
            // A client can change its caret before notifying surrounding-text watchers.
            assert(plugin.captureFocusedDictationTarget("unnotified-caret"));
            assert(plugin.updateOriginalDictationPreedit("unnotified-caret", "draft"));
            editor.surroundingText().setCursor(1, 1);
            assert(!plugin.updateOriginalDictationPreedit("unnotified-caret", "stale"));
            assert(panel.clientPreedit().empty() && editor.previews.back().empty());
            assert(editor.committed.empty());
            assert(plugin.cancelDictationTarget("unnotified-caret"));
            assert(plugin.captureFocusedDictationTarget("final"));
            assert(plugin.updateOriginalDictationPreedit("final", "draft"));
            assert(plugin.commitOriginalDictationTarget("final", "corrected"));
            assert(!plugin.commitLocalDictationTarget("final", "again"));
            assert(!plugin.updateDictationPreedit("final", "late"));
            assert(panel.clientPreedit().empty() && editor.previews.back().empty());
            assert(editor.committed == std::vector<std::string>{"corrected"});
            editor.focusOut();
            RecordingInputContext terminal(instance.inputContextManager(), "ghostty");
            terminal.focusIn();
            terminal.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
            terminal.surroundingText().setText("", 0, 0);
            assert(plugin.captureFocusedDictationTarget("unsafe"));
            assert(!plugin.updateDictationPreedit("unsafe", "blocked"));
            terminal.focusOut(); editor.focusIn();
            assert(plugin.captureFocusedDictationTarget("destroy-preview"));
            assert(plugin.updateDictationPreedit("destroy-preview", "unfinished"));
        }
        assert(!plugin.updateDictationPreedit("destroy-preview", "late"));
        {
            RecordingInputContext editor(instance.inputContextManager(), "qt-editor");
            editor.focusIn();
            editor.surroundingText().invalidate();
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
            assert(plugin.captureFocusedDictationTarget("continuous"));
            assert(plugin.updateOriginalDictationPreedit("continuous", "你"));
            editor.updateSurroundingText();
            assert(editor.inputPanel().clientPreedit().toString() == "你");
            assert(plugin.updateOriginalDictationPreedit("continuous", "你好"));
            assert(editor.inputPanel().clientPreedit().toStringForCommit().empty());
            assert(editor.committed.empty());
            assert(plugin.commitOriginalDictationTarget("continuous", "same"));
            assert(editor.inputPanel().clientPreedit().empty());
            assert(!plugin.commitOriginalDictationTarget("continuous", "again"));
            assert(editor.committed == std::vector<std::string>{"same"});
            editor.setCapabilityFlags(fcitx::CapabilityFlags(fcitx::CapabilityFlag::Preedit) |
                                      fcitx::CapabilityFlag::SurroundingText);
            assert(plugin.captureFocusedDictationTarget("advertised"));
            assert(!plugin.updateOriginalDictationPreedit("advertised", "missing"));
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
            assert(!plugin.updateDictationPreedit("advertised", "withdrawn"));
            assert(plugin.cancelDictationTarget("advertised"));
            assert(plugin.captureFocusedDictationTarget("blocked-preview"));
            assert(plugin.updateDictationPreedit("blocked-preview", "temporary"));
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Password);
            assert(editor.inputPanel().clientPreedit().empty());
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
            assert(!plugin.updateDictationPreedit("blocked-preview", "revived"));
            assert(plugin.cancelDictationTarget("blocked-preview"));
            assert(plugin.captureFocusedDictationTarget("return-no-text"));
            assert(plugin.updateDictationPreedit("return-no-text", "temporary"));
            editor.focusOut();
            assert(editor.inputPanel().clientPreedit().empty());
            assert(!plugin.commitDictationTarget("return-no-text", "background"));
            assert(!plugin.commitLocalDictationTarget("return-no-text", "no focus"));
            editor.focusIn();
            assert(!plugin.updateDictationPreedit("return-no-text", "interrupted"));
            assert(!plugin.updateOriginalDictationPreedit("return-no-text", "interrupted"));
            assert(!plugin.commitOriginalDictationTarget("return-no-text", "interrupted"));
            assert(!plugin.commitDictationTarget("return-no-text", "interrupted"));
            assert(plugin.commitLocalDictationTarget("return-no-text", "returned"));
            assert(!plugin.commitLocalDictationTarget("return-no-text", "again"));
            editor.surroundingText().setText("abc", 1, 1);
            assert(plugin.captureFocusedDictationTarget("lost-text"));
            assert(plugin.updateOriginalDictationPreedit("lost-text", "visible"));
            editor.surroundingText().invalidate();
            editor.updateSurroundingText();
            assert(editor.inputPanel().clientPreedit().empty());
            assert(!plugin.updateOriginalDictationPreedit("lost-text", "lost"));
            editor.focusOut(); editor.focusIn();
            editor.surroundingText().invalidate();
            assert(!plugin.commitLocalDictationTarget("lost-text", "must not write"));
            editor.focusOut();
            {
                RecordingInputContext original(instance.inputContextManager(), "browser");
                original.focusIn();
                original.surroundingText().setText("", 0, 0);
                for (const auto *ticket : {"rebuilt", "retired", "no-proof", "selected", "terminal-cap"})
                    assert(plugin.captureFocusedDictationTarget(ticket));
                original.focusOut();
            }
            editor.focusIn();
            assert(!plugin.commitLocalDictationTarget("no-proof", "must not write"));
            assert(plugin.cancelDictationTarget("retired"));
            editor.surroundingText().setText("abc", 1, 0);
            assert(!plugin.commitLocalDictationTarget("selected", "must not write"));
            editor.surroundingText().setCursor(1, 1);
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Terminal);
            assert(!plugin.commitLocalDictationTarget("terminal-cap", "must not write"));
            editor.setCapabilityFlags(fcitx::CapabilityFlags{});
            assert(!plugin.commitLocalDictationTarget("retired", "must not write"));
            assert(!plugin.commitDictationTarget("rebuilt", "strict must not redirect"));
            assert(plugin.commitLocalDictationTarget("rebuilt", "new client"));
            assert(!plugin.commitLocalDictationTarget("rebuilt", "duplicate"));
            const std::string large = std::string(300 * 1024, '\n') + "end";
            editor.surroundingText().setText(large, 0, 0);
            editor.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
            assert(plugin.captureFocusedDictationTarget("large-fixed"));
            assert(!plugin.updateOriginalDictationPreedit("large-fixed", "not missing"));
            assert(plugin.commitOriginalDictationTarget("large-fixed", "fixed"));
            assert(plugin.captureFocusedDictationTarget("large"));
            editor.surroundingText().setCursor(100, 100);
            assert(!plugin.commitOriginalDictationTarget("large", "changed"));
            assert(plugin.commitLocalDictationTarget("large", "large caret"));
            assert(plugin.captureFocusedDictationTarget("large-selection"));
            editor.surroundingText().setCursor(101, 100);
            assert(!plugin.commitLocalDictationTarget("large-selection", "must not write"));
            editor.surroundingText().invalidate();
            assert(!plugin.commitLocalDictationTarget("large-selection", "must not write"));
            editor.focusOut();
            {
                RecordingInputContext unsafe(instance.inputContextManager(), "browser");
                unsafe.focusIn();
                assert(plugin.captureFocusedDictationTarget("sensitive-before-destroy"));
                unsafe.setCapabilityFlags(fcitx::CapabilityFlag::Sensitive);
                unsafe.setCapabilityFlags(fcitx::CapabilityFlags{});
            }
            editor.focusIn();
            editor.surroundingText().setText("", 0, 0);
            assert(!plugin.commitLocalDictationTarget("sensitive-before-destroy", "must not write"));
            assert((editor.committed == std::vector<std::string>{"same", "returned", "new client", "fixed", "large caret"}));
        }
        first.focusIn();
        const auto beforeRejections = first.committed.size();
        first.surroundingText().setText("abc", 1, 1);
        assert(plugin.captureFocusedDictationTarget("private-ticket"));
        first.surroundingText().setCursor(1, 0);
        assert(!plugin.commitDictationTarget("private-ticket", "private-payload"));
        first.surroundingText().setText("xyz", 1, 1);
        assert(!plugin.commitDictationTarget("private-ticket", "private-payload"));
        first.surroundingText().setText("abc", 1, 1);
        assert(!plugin.commitDictationTarget("private-ticket", std::string(256 * 1024 + 1, 'a')));
        assert(!plugin.commitDictationTarget("private-ticket", std::string(1, '\0')));
        assert(!plugin.commitDictationTarget("private-ticket", "\xff"));
        assert(plugin.cancelDictationTarget("private-ticket"));
        first.surroundingText().invalidate();
        assert(plugin.captureFocusedDictationTarget("initially-invalid"));
        first.surroundingText().setText("", 0, 0);
        assert(!plugin.commitDictationTarget("initially-invalid", "private-payload"));
        assert(plugin.cancelDictationTarget("initially-invalid"));
        assert(first.committed.size() == beforeRejections && second.committed.empty());
        assert(plugin.captureFocusedDictationTarget("uncertain-target"));
        first.surroundingText().invalidate();
        const auto committedBeforeInvalidTarget = first.committed.size();
        assert(!plugin.commitDictationTarget("uncertain-target", "must-not-write"));
        assert(first.committed.size() == committedBeforeInvalidTarget);
        assert(!plugin.commitDictationTarget("uncertain-target", "retry-must-not-write"));
        assert(first.committed.size() == committedBeforeInvalidTarget);
        first.surroundingText().setText("", 0, 0);
        first.focusOut();
        RecordingInputContext noSurrounding(instance.inputContextManager());
        noSurrounding.surroundingText().invalidate();
        fcitx::OpenLessInputTargetContract::type(plugin, noSurrounding);
        noSurrounding.focusIn();
        noSurrounding.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
        assert(plugin.captureFocusedDictationTarget("legacy-continuous"));
        assert(plugin.commitDictationTarget("legacy-continuous", "once"));
        assert(!plugin.commitDictationTarget("legacy-continuous", "twice"));
        assert(plugin.captureFocusedDictationTarget("no-surrounding"));
        assert(plugin.updateDictationPreedit("no-surrounding", "temporary"));
        noSurrounding.focusOut();
        second.focusIn();
        second.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
        second.surroundingText().invalidate();
        assert(!plugin.commitLocalDictationTarget("no-surrounding", "unknown caret"));
        second.surroundingText().setText("abc", 1, 1);
        assert(!plugin.updateDictationPreedit("no-surrounding", "other window"));
        assert(!plugin.commitDictationTarget("no-surrounding", "background"));
        assert(plugin.cancelDictationTarget("no-surrounding"));
        second.focusOut();
        // savedIc_ is not evidence that capture took place while focused.
        assert(plugin.captureDictationTarget("late-capture"));
        noSurrounding.focusIn();
        assert(!plugin.updateDictationPreedit("late-capture", "late"));
        assert(!plugin.commitDictationTarget("late-capture", "late"));
        assert(noSurrounding.committed == std::vector<std::string>{"once"});
        assert(second.committed.empty() && second.previews.empty());
        noSurrounding.focusOut();
        first.focusIn();
        assert(plugin.captureFocusedDictationTarget("sensitive-later"));
        first.setCapabilityFlags(fcitx::CapabilityFlag::Sensitive);
        assert(!plugin.commitDictationTarget("sensitive-later", "must not leak"));
        first.setCapabilityFlags(fcitx::CapabilityFlags{});
        plugin.cancelDictationTarget("sensitive-later");
        // Material segments share an actual captured surrounding-text range,
        // not merely the same InputContext/window. Reselection must stop before
        // an image/path could replace unrelated text in this very same editor.
        first.focusIn();
        first.surroundingText().setText("hello", 5, 5);
        fcitx::OpenLessInputTargetContract::type(plugin, first);
        assert(plugin.captureDictationTarget("material"));
        first.focusOut();
        second.focusIn();
        assert(plugin.beginMaterialDelivery("material"));
        assert(!plugin.commitDictationTarget("material", "wrong entry point"));
        assert(plugin.commitDictationMaterial("material", " A"));
        first.surroundingText().setText("hello A", 7, 7);
        assert(plugin.materialTargetStatus("material") == 1);
        const auto committed = first.committed.size();
        const auto forwarded = first.forwarded;
        first.surroundingText().setCursor(2, 0);
        assert(plugin.materialTargetStatus("material") == -1);
        assert(!plugin.pasteDictationTarget("material"));
        assert(!plugin.commitDictationMaterial("material", "must not replace the new selection"));
        assert(first.committed.size() == committed);
        assert(first.forwarded == forwarded);
        assert(plugin.cancelDictationTarget("material"));
        // A valid image dispatch may leave the range unchanged when a client
        // cannot consume images. The following path still has its own checked
        // range and is never an automatic replay of an earlier segment.
        first.surroundingText().setText("hello", 5, 5);
        assert(plugin.captureDictationTarget("material-path"));
        first.focusOut();
        second.focusIn();
        assert(plugin.beginMaterialDelivery("material-path"));
        assert(plugin.pasteDictationTarget("material-path"));
        assert(plugin.materialTargetStatus("material-path") == 1);
        assert(plugin.commitDictationMaterial("material-path", " /owned/image.png"));
        first.surroundingText().setText("hello /owned/image.png", 22, 22);
        assert(plugin.materialTargetStatus("material-path") == 1);
        assert(plugin.cancelDictationTarget("material-path"));
        second.focusOut();
        first.focusOut();

        // Ask retains a checked invocation while its own composer has focus.
        // Changing the currently focused IC must never redirect its delivery.
        first.focusIn();
        first.surroundingText().setText("aね🙂z", 3, 1);
        assert(plugin.captureAskTarget("ask-selection"));
        assert(plugin.askTargetSelection("ask-selection") == "ね🙂");
        first.focusOut(); second.focusIn();
        const auto secondBeforeAsk = second.committed.size();
        assert(!plugin.commitAskTarget("ask-selection", "insert", false));
        first.surroundingText().setCursor(4, 2);
        assert(!plugin.commitAskTarget("ask-selection", "changed range", true));
        first.surroundingText().setText("aね🙂z", 3, 1);
        assert(plugin.commitAskTarget("ask-selection", "replacement", true));
        assert(!plugin.commitDictationTarget("ask-selection", "replay before receipt"));
        assert(first.committed.back() == "replacement");
        assert(plugin.askTargetStatus("ask-selection") == 0); // dispatch is not a client receipt
        first.surroundingText().setText("areplacementz", 12, 12);
        assert(plugin.askTargetStatus("ask-selection") == 1);
        first.surroundingText().setText("unrelated user edit", 0, 0);
        assert(plugin.askTargetStatus("ask-selection") == -1);
        assert(!plugin.commitAskTarget("ask-selection", "duplicate", true));
        assert(!plugin.captureAskTarget("ask-selection"));
        assert(second.committed.size() == secondBeforeAsk);
        second.focusOut(); first.focusIn();
        first.surroundingText().setText("hello", 5, 5);
        assert(plugin.captureAskTarget("ask-caret"));
        assert(!plugin.commitAskTarget("ask-caret", "destructive", true));
        first.focusOut();
        assert(plugin.commitAskTarget("ask-caret", " insert", false));
        assert(first.committed.back() == " insert");
        assert(plugin.askTargetStatus("ask-caret") == 0);
        first.surroundingText().setText("hello insert", 12, 12);
        assert(plugin.askTargetStatus("ask-caret") == 1);
        assert(!plugin.commitAskTarget("ask-caret", "late", false));

        // Password and Sensitive capability flags are both hard read/write
        // barriers. The application name is not a sufficient substitute:
        // browsers can host password fields under a generic executable name.
        {
            RecordingInputContext sensitive(instance.inputContextManager());
            sensitive.setCapabilityFlags(fcitx::CapabilityFlag::Sensitive);
            assert(sensitive.capabilityFlags().test(fcitx::CapabilityFlag::Sensitive));
            sensitive.surroundingText().setText("must never be read", 18, 18);
            fcitx::OpenLessInputTargetContract::type(plugin, sensitive);
            fcitx::OpenLessInputTargetContract::select(plugin, sensitive);
            const auto surrounding = plugin.getSurroundingText();
            assert(surrounding.rfind("0\x1f", 0) == 0);
            assert(surrounding.find("must never be read") == std::string::npos);
            assert(!plugin.captureDictationTarget("sensitive-dictation"));
            assert(plugin.captureSelectionTarget("sensitive-selection").empty());
            assert(!plugin.commitText("must not write"));
        }

        {
            fcitx::OpenLessInputTargetContract::setSelectionCacheReader(plugin, "original");
            RecordingInputContext destroyed(instance.inputContextManager());
            destroyed.surroundingText().setText("original", 8, 0);
            fcitx::OpenLessInputTargetContract::type(plugin, destroyed);
            fcitx::OpenLessInputTargetContract::select(plugin, destroyed);
            assert(plugin.captureDictationTarget("destroyed-dictation"));
            assert(plugin.captureSelectionTarget("destroyed-selection") == "original");
        }
        // Destruction emits the actual InputContextDestroyed event. Both
        // ticket maps must drop the raw handle before either late write runs.
        assert(!plugin.commitDictationTarget("destroyed-dictation", "late write"));
        assert(!plugin.applySelectionTarget("destroyed-selection", "original", "late write"));

        // ---- 选区读取模型：应用自报的选区优先，PRIMARY 兜底 ----
        // 键盘选中文本时应用不会把内容导出到 PRIMARY，所以 surrounding 的
        // anchor != cursor 才是首选；两者都有时以 surrounding 为准（它能保证
        // 后面 Apply 要替换的就是这一段）。
        {
            RecordingInputContext ctx(instance.inputContextManager());
            ctx.surroundingText().setText("stale app selection", 19, 0);
            fcitx::OpenLessInputTargetContract::select(plugin, ctx);
            fcitx::OpenLessInputTargetContract::setSelectionCacheReader(
                plugin, "fresh primary");
            assert(plugin.captureSelectionTarget("fresh-primary") == "stale app selection");
            assert(plugin.getSelectionText() == "stale app selection");
            assert(plugin.cancelSelectionTarget("fresh-primary"));
        }
        // surrounding 里没有选区（cursor == anchor，只是光标）→ 用 PRIMARY。
        {
            RecordingInputContext caretOnly(instance.inputContextManager());
            caretOnly.surroundingText().setText("just a caret", 5, 5);
            fcitx::OpenLessInputTargetContract::select(plugin, caretOnly);
            fcitx::OpenLessInputTargetContract::setSelectionCacheReader(plugin, "mouse pick");
            assert(plugin.captureSelectionTarget("mouse-pick") == "mouse pick");
            assert(plugin.cancelSelectionTarget("mouse-pick"));
        }
        // 两边都没有 → 判失效：不退回上一次的文本。
        {
            RecordingInputContext imageSelection(instance.inputContextManager());
            imageSelection.surroundingText().setText("previous selection", 18, 18);
            fcitx::OpenLessInputTargetContract::select(plugin, imageSelection);
            fcitx::OpenLessInputTargetContract::setSelectionCacheReader(plugin, "");
            assert(plugin.getSelectionText().empty());
            assert(plugin.captureSelectionTarget("no-text").empty());
            assert(!plugin.applySelectionTarget("no-text", "previous selection", "x"));
            // 没捕获到目标，也就没有 ticket 可释放（这不是错误路径）。
            assert(!plugin.cancelSelectionTarget("no-text"));
        }
        // 恢复注入值后，同一 ticket 名可以重新捕获（不残留旧状态）。
        // 这里故意让 surrounding 只有光标（cursor == anchor），验证 PRIMARY 兜底。
        {
            fcitx::OpenLessInputTargetContract::setSelectionCacheReader(plugin, "again");
            RecordingInputContext again(instance.inputContextManager());
            again.surroundingText().setText("again again", 3, 3);
            fcitx::OpenLessInputTargetContract::select(plugin, again);
            assert(plugin.captureSelectionTarget("recovered") == "again");
            assert(plugin.cancelSelectionTarget("recovered"));
        }
    }
    std::filesystem::remove_all(config);
}
