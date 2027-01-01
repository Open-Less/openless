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
    explicit RecordingInputContext(fcitx::InputContextManager &manager,
                                   const char *program = "openless-contract")
        : InputContext(manager, program) { created(); }
    ~RecordingInputContext() override { destroy(); }
    const char *frontend() const override { return "contract"; }
    std::vector<std::string> committed;
    unsigned forwarded = 0;
protected:
    void commitStringImpl(const std::string &text) override { committed.push_back(text); }
    void deleteSurroundingTextImpl(int, unsigned int) override {}
    void forwardKeyImpl(const fcitx::ForwardKeyEvent &) override { ++forwarded; }
    void updatePreeditImpl() override {}
};

namespace fcitx {
struct OpenLessInputTargetContract {
    static void select(OpenLess &plugin, InputContext &context) { plugin.selectionIc_ = &context; }
    static void type(OpenLess &plugin, InputContext &context) { plugin.savedIc_ = &context; }
    static void setPrimaryReader(
        OpenLess &plugin,
        openless_selection::PrimarySelectionSnapshot snapshot) {
        plugin.primarySelectionReader_ =
            [snapshot = std::move(snapshot)]() { return snapshot; };
    }
    static void setPrimaryText(OpenLess &plugin, std::string text) {
        setPrimaryReader(plugin, {openless_selection::PrimarySelectionStatus::Text, std::move(text), {}});
    }
    static void verifySetHotkeyRawPreservesConfig(OpenLess &plugin) {
        fcitx::RawConfig seed;
        seed.setValueByPath("CustomDictationKey", "Control+Alt+space");
        seed.setValueByPath("QaRawSym", "59");
        seed.setValueByPath("QaRawStates", "5");
        seed.setValueByPath("QuickNoteRawSym", "110");
        seed.setValueByPath("QuickNoteRawStates", "12");
        seed.setValueByPath("SelectionPolishRawSym", "120");
        seed.setValueByPath("SelectionPolishRawStates", "8");
        seed.setValueByPath("TranslationRawSym", "65505");
        seed.setValueByPath("TranslationRawStates", "0");
        seed.setValueByPath("SwitchStyleRawSym", "115");
        seed.setValueByPath("SwitchStyleRawStates", "12");
        seed.setValueByPath("SkipAutoStyleRawSym", "32");
        seed.setValueByPath("SkipAutoStyleRawStates", "8");
        seed.setValueByPath("OpenAppRawSym", "111");
        seed.setValueByPath("OpenAppRawStates", "12");
        seed.setValueByPath("StylePackHotkeyCount", "1");
        seed.setValueByPath("StylePackHotkey0Id", "pack-a");
        seed.setValueByPath("StylePackHotkey0Sym", "97");
        seed.setValueByPath("StylePackHotkey0States", "8");
        fcitx::safeSaveAsIni(seed, "conf/openless.conf");
        plugin.reloadConfig();
        assert(plugin.triggerRawSym_ == 0x20 && plugin.triggerRawStates_ == 0x0c);
        plugin.setHotkeyRaw(0xffe4, 0);
        plugin.reloadConfig();
        assert(plugin.triggerRawSym_ == 0xffe4 && plugin.triggerRawStates_ == 0);
        assert(plugin.qaRawSym_ == 59 && plugin.qaRawStates_ == 5);
        assert(plugin.quickNoteRawSym_ == 110 && plugin.quickNoteRawStates_ == 12);
        assert(plugin.selectionPolishRawSym_ == 120 && plugin.selectionPolishRawStates_ == 8);
        assert(plugin.translationRawSym_ == 65505 && plugin.translationRawStates_ == 0);
        assert(plugin.switchStyleRawSym_ == 115 && plugin.switchStyleRawStates_ == 12);
        assert(plugin.skipAutoStyleRawSym_ == 32 && plugin.skipAutoStyleRawStates_ == 8);
        assert(plugin.openAppRawSym_ == 111 && plugin.openAppRawStates_ == 12);
        assert(plugin.stylePackHotkeys_.size() == 1 &&
               std::get<0>(plugin.stylePackHotkeys_[0]) == "pack-a" &&
               std::get<1>(plugin.stylePackHotkeys_[0]) == 97 &&
               std::get<2>(plugin.stylePackHotkeys_[0]) == 8);
    }
    static void verifyOfflineKeysPassThrough(OpenLess &plugin, RecordingInputContext &ic) {
        assert(!plugin.isRegistered());
        ic.focusIn();
        // These could be persisted shortcuts even when the D-Bus addon is disabled.
        for (const auto sym : {0xffcau, 0xffeau, 0xfe03u}) {
            plugin.setHotkeyRaw(sym, 0);
            for (bool release : {false, true}) {
                KeyEvent event(&ic, Key(static_cast<KeySym>(sym)), release);
                ic.keyEvent(event);
                assert(!event.accepted());
                assert(!plugin.physicalDictation_.held);
            }
        }
        ic.focusOut();
    }
};
}

int main() {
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
        fcitx::OpenLessInputTargetContract::verifySetHotkeyRawPreservesConfig(plugin);
        {
            RecordingInputContext hotkeyIc(instance.inputContextManager());
            fcitx::OpenLessInputTargetContract::verifyOfflineKeysPassThrough(plugin, hotkeyIc);
        }
        // No unverified selection may cause a copy shortcut, including ordinary editors.
        using Status = openless_selection::PrimarySelectionStatus;
        for (auto program : {"", "gedit", "konsole", "org.gnome.Terminal", "Alacritty",
                             "/usr/bin/st", "org.wezfurlong.wezterm", "foot",
                             "KGX", "org.keepassxc.KeePassXC"}) {
            RecordingInputContext context(instance.inputContextManager(), program);
            fcitx::OpenLessInputTargetContract::select(plugin, context);
            for (auto status : {Status::Unsupported, Status::ReadFailed, Status::NoText, Status::NoSelection}) {
                fcitx::OpenLessInputTargetContract::setPrimaryReader(plugin, {status, "stale", {}});
                assert(plugin.getSelectionText().empty());
                assert(plugin.captureSelectionTarget("absent").empty());
                assert(context.forwarded == 0);
                assert(context.committed.empty());
            }
        }
        fcitx::OpenLessInputTargetContract::setPrimaryText(plugin, "foo");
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
        assert(plugin.applySelectionTarget("preview", "foo", "replacement") == fcitx::OpenLess::Dispatched);
        assert(plugin.selectionTargetStatus("preview") == 0);
        assert(!plugin.applySelectionTarget("preview", "foo", "replacement"));
        assert(first.committed == std::vector<std::string>{"replacement"});
        // A client reports its new surrounding text after commit. Undo still
        // uses the captured offsets after the ticket has been transferred.
        first.surroundingText().setText("replacement foo", 11, 11);
        assert(plugin.selectionTargetStatus("preview") == 1);
        assert(plugin.revertSelectionTarget("preview"));
        assert(first.committed.back() == "foo");
        assert(!plugin.revertSelectionTarget("preview"));

        RecordingInputContext second(instance.inputContextManager());
        fcitx::OpenLessInputTargetContract::type(plugin, first);
        first.focusIn();
        assert(plugin.captureDictationTarget("dictation"));
        fcitx::OpenLessInputTargetContract::type(plugin, second);
        assert(plugin.commitDictationTarget("dictation", "original target") == fcitx::OpenLess::Dispatched);
        assert(first.committed.back() == "original target");
        assert(second.committed.empty());
        assert(plugin.cancelDictationTarget("dictation"));
        assert(!plugin.commitDictationTarget("dictation", "late write"));
        assert(!plugin.captureDictationTarget("dictation")); // A late capture cannot revive a cancelled ticket.
        assert(plugin.captureFocusedDictationTarget("stale-focus"));
        first.focusOut(); first.focusIn();
        assert(!plugin.commitDictationTarget("stale-focus", "must not revive"));
        assert(plugin.captureFocusedDictationTarget("sensitive-later"));
        first.setCapabilityFlags(fcitx::CapabilityFlag::Sensitive);
        assert(plugin.captureFocusedDictationTarget("password-focus") == fcitx::OpenLess::Blocked);
        assert(plugin.commitDictationTarget("sensitive-later", "must not leak") ==
               fcitx::OpenLess::Revoked);
        first.setCapabilityFlags(fcitx::CapabilityFlags{});
        plugin.cancelDictationTarget("stale-focus"); plugin.cancelDictationTarget("sensitive-later");
        first.surroundingText().invalidate();
        assert(plugin.captureFocusedDictationTarget("whole") == fcitx::OpenLess::WholeText);
        const auto wholeCount = first.committed.size();
        assert(plugin.commitDictationTarget("whole", "first and last") == fcitx::OpenLess::Dispatched);
        assert(plugin.materialTargetStatus("whole") == -1);
        assert(plugin.commitDictationTarget("whole", "again") == fcitx::OpenLess::Revoked);
        assert(first.committed.size() == wholeCount + 1);
        assert(first.committed.back() == "first and last");
        assert(plugin.cancelDictationTarget("whole"));
        // Material segments share an actual captured surrounding-text range,
        // not merely the same InputContext/window. Reselection must stop before
        // an image/path could replace unrelated text in this very same editor.
        first.focusIn();
        first.surroundingText().setText("hello", 5, 5);
        fcitx::OpenLessInputTargetContract::type(plugin, first);
        assert(plugin.captureDictationTarget("echo") == fcitx::OpenLess::Observable);
        const auto beforeEcho = first.committed.size();
        assert(plugin.commitDictationTarget("echo", " 中") == fcitx::OpenLess::Dispatched);
        assert(plugin.materialTargetStatus("echo") == 0);
        assert(!plugin.commitDictationTarget("echo", " 中"));
        assert(!plugin.sendReturnDictationTarget("echo"));
        first.surroundingText().setText("hello 中", 7, 7);
        assert(plugin.materialTargetStatus("echo") == 1);
        assert(first.committed.size() == beforeEcho + 1);
        assert(plugin.cancelDictationTarget("echo"));
        first.surroundingText().setText("hello", 5, 5);
        assert(plugin.captureDictationTarget("material"));
        assert(plugin.beginMaterialDelivery("material"));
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
        assert(plugin.beginMaterialDelivery("material-path"));
        assert(plugin.pasteDictationTarget("material-path"));
        assert(plugin.materialTargetStatus("material-path") == 1);
        assert(plugin.commitDictationMaterial("material-path", " /owned/image.png"));
        first.surroundingText().setText("hello /owned/image.png", 22, 22);
        assert(plugin.materialTargetStatus("material-path") == 1);
        assert(plugin.cancelDictationTarget("material-path"));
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

        first.focusIn();
        assert(!plugin.commitDictationTarget("ask-caret", "duplicate"));
        assert(!plugin.sendReturnDictationTarget("ask-caret"));
        assert(!plugin.beginMaterialDelivery("ask-caret"));
        assert(plugin.materialTargetStatus("ask-caret") == -1);
        assert(plugin.askTargetStatus("ask-caret") == 1);

        // Reusing the same field and text cannot re-enable an invalid ticket.
        const auto rejectDelivery = [&](const std::string &ticket) {
            const auto writes = first.committed.size();
            const auto keys = first.forwarded;
            assert(plugin.dictationTargetSurrounding(ticket).rfind("0\x1f", 0) == 0);
            assert(!plugin.commitDictationTarget(ticket, "late"));
            assert(!plugin.sendReturnDictationTarget(ticket));
            assert(!plugin.beginMaterialDelivery(ticket));
            assert(plugin.materialTargetStatus(ticket) == -1);
            assert(!plugin.commitDictationMaterial(ticket, "late"));
            assert(!plugin.pasteDictationTarget(ticket));
            assert(!plugin.commitAskTarget(ticket, "late", false));
            assert(first.committed.size() == writes && first.forwarded == keys);
        };
        rejectDelivery("unknown");
        for (bool password : {false, true}) {
            for (bool started : {false, true}) {
                const auto ticket = std::string(password ? "password" : "refocus") +
                                    (started ? "-pending" : "-before");
                first.surroundingText().setText("hello", 5, 5);
                assert(plugin.captureFocusedDictationTarget(ticket));
                assert(!plugin.commitAskTarget(ticket, "not Ask", false));
                if (started) {
                    assert(plugin.beginMaterialDelivery(ticket));
                    assert(!plugin.beginMaterialDelivery(ticket));
                    assert(!plugin.commitDictationTarget(ticket, "not a segment"));
                    assert(plugin.commitDictationMaterial(ticket, "!"));
                    assert(plugin.materialTargetStatus(ticket) == 0);
                    first.surroundingText().setText("hello!", 6, 6);
                }
                if (password) {
                    first.setCapabilityFlags(fcitx::CapabilityFlag::Password);
                    rejectDelivery(ticket);
                    first.setCapabilityFlags(fcitx::CapabilityFlags{});
                } else {
                    first.focusOut();
                    first.focusIn();
                }
                rejectDelivery(ticket);
                plugin.cancelDictationTarget(ticket);
            }
        }
        first.focusOut();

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
            const auto surrounding = plugin.getFocusedSurroundingText();
            assert(surrounding.rfind("0\x1f", 0) == 0);
            assert(surrounding.find("must never be read") == std::string::npos);
            assert(!plugin.captureDictationTarget("sensitive-dictation"));
            assert(plugin.captureSelectionTarget("sensitive-selection").empty());
            assert(plugin.getSelectionText().empty());
            assert(sensitive.forwarded == 0);
            assert(!plugin.commitDictationTarget("sensitive-dictation", "must not write"));
        }

        {
            fcitx::OpenLessInputTargetContract::setPrimaryText(plugin, "original");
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
            fcitx::OpenLessInputTargetContract::setPrimaryText(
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
            fcitx::OpenLessInputTargetContract::setPrimaryText(plugin, "mouse pick");
            assert(plugin.captureSelectionTarget("mouse-pick") == "mouse pick");
            assert(plugin.applySelectionTarget("mouse-pick", "mouse pick", "replacement") ==
                   fcitx::OpenLess::Unsupported);
            assert(caretOnly.committed.empty());
            assert(plugin.cancelSelectionTarget("mouse-pick"));
        }
        // 两边都没有 → 判失效：不退回上一次的文本。
        {
            RecordingInputContext imageSelection(instance.inputContextManager());
            imageSelection.surroundingText().setText("previous selection", 18, 18);
            fcitx::OpenLessInputTargetContract::select(plugin, imageSelection);
            fcitx::OpenLessInputTargetContract::setPrimaryText(plugin, "");
            assert(plugin.getSelectionText().empty());
            assert(plugin.captureSelectionTarget("no-text").empty());
            assert(!plugin.applySelectionTarget("no-text", "previous selection", "x"));
            // 没捕获到目标，也就没有 ticket 可释放（这不是错误路径）。
            assert(!plugin.cancelSelectionTarget("no-text"));
        }
        // 恢复注入值后，同一 ticket 名可以重新捕获（不残留旧状态）。
        // 这里故意让 surrounding 只有光标（cursor == anchor），验证 PRIMARY 兜底。
        {
            fcitx::OpenLessInputTargetContract::setPrimaryText(plugin, "again");
            RecordingInputContext again(instance.inputContextManager());
            again.surroundingText().setText("again again", 3, 3);
            fcitx::OpenLessInputTargetContract::select(plugin, again);
            assert(plugin.captureSelectionTarget("recovered") == "again");
            assert(plugin.cancelSelectionTarget("recovered"));
        }
    }
    std::filesystem::remove_all(config);
}
