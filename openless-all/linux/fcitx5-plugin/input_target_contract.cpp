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
}

class RecordingInputContext final : public fcitx::InputContext {
public:
    explicit RecordingInputContext(fcitx::InputContextManager &manager)
        : InputContext(manager, "openless-contract") { created(); }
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
    static void setSelectionCacheReader(OpenLess &plugin, std::string text) {
        plugin.selectionCacheReader_ = [text = std::move(text)]() { return text; };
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
        fcitx::OpenLessInputTargetContract::setPrimaryReader(
            plugin, openless_selection::PrimarySelectionSnapshot{});
        RecordingInputContext first(instance.inputContextManager());
        fcitx::OpenLessInputTargetContract::select(plugin, first);
        first.surroundingText().setText("foo foo", 3, 0);
        assert(plugin.captureSelectionTarget("selection") == "foo");
        first.surroundingText().setCursor(7, 4);
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        assert(first.committed.empty());
        first.surroundingText().setCursor(3, 3);
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        first.surroundingText().setText("foo bar", 3, 0);
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        first.surroundingText().invalidate();
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        first.surroundingText().setText("foo foo", 3, 0);
        assert(plugin.rekeySelectionTarget("selection", "preview"));
        assert(!plugin.applySelectionTarget("selection", "foo", "replacement"));
        assert(plugin.applySelectionTarget("preview", "foo", "replacement"));
        assert(first.committed == std::vector<std::string>{"replacement"});
        first.surroundingText().setText("replacement foo", 11, 11);
        assert(plugin.revertSelectionTarget("preview"));
        assert(first.committed.back() == "foo");
        assert(!plugin.revertSelectionTarget("preview"));

        RecordingInputContext second(instance.inputContextManager());
        fcitx::OpenLessInputTargetContract::type(plugin, first);
        assert(plugin.captureDictationTarget("dictation"));
        fcitx::OpenLessInputTargetContract::type(plugin, second);
        assert(plugin.commitDictationTarget("dictation", "original target"));
        assert(first.committed.back() == "original target");
        assert(second.committed.empty());
        assert(plugin.cancelDictationTarget("dictation"));
        assert(!plugin.commitDictationTarget("dictation", "late write"));
        assert(!plugin.captureDictationTarget("dictation"));
        first.focusIn();
        first.surroundingText().setText("hello", 5, 5);
        fcitx::OpenLessInputTargetContract::type(plugin, first);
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

        {
            RecordingInputContext destroyed(instance.inputContextManager());
            destroyed.surroundingText().setText("original", 8, 0);
            fcitx::OpenLessInputTargetContract::type(plugin, destroyed);
            fcitx::OpenLessInputTargetContract::select(plugin, destroyed);
            assert(plugin.captureDictationTarget("destroyed-dictation"));
            assert(plugin.captureSelectionTarget("destroyed-selection") == "original");
        }
        assert(!plugin.commitDictationTarget("destroyed-dictation", "late write"));
        assert(!plugin.applySelectionTarget("destroyed-selection", "original", "late write"));

        {
            RecordingInputContext fresh(instance.inputContextManager());
            fresh.surroundingText().setText("stale app selection", 19, 0);
            fcitx::OpenLessInputTargetContract::select(plugin, fresh);
            fcitx::OpenLessInputTargetContract::setPrimaryReader(
                plugin, primarySnapshot(PrimarySelectionStatus::Text, "fresh primary"));
            assert(plugin.captureSelectionTarget("fresh-primary") == "fresh primary");
            assert(plugin.getSelectionText() == "fresh primary");
            assert(plugin.cancelSelectionTarget("fresh-primary"));
        }
        {
            fcitx::OpenLessInputTargetContract::setPrimaryReader(
                plugin,
                primarySnapshot(PrimarySelectionStatus::NoText, std::string(),
                                "image/png, text/html"));
            assert(plugin.getSelectionText().empty());
            RecordingInputContext imageSelection(instance.inputContextManager());
            imageSelection.surroundingText().setText("previous selection", 18, 0);
            fcitx::OpenLessInputTargetContract::select(plugin, imageSelection);
            assert(plugin.captureSelectionTarget("no-text").empty());
            assert(!plugin.applySelectionTarget("no-text", "previous selection", "x"));
            assert(!plugin.cancelSelectionTarget("no-text"));
        }
        {
            RecordingInputContext fallback(instance.inputContextManager());
            fallback.surroundingText().setText("foo foo", 3, 0);
            fcitx::OpenLessInputTargetContract::select(plugin, fallback);
            fcitx::OpenLessInputTargetContract::setPrimaryReader(
                plugin, primarySnapshot(PrimarySelectionStatus::Unsupported, std::string(),
                                       "compositor has no ext_data_control_manager_v1"));
            assert(plugin.captureSelectionTarget("probe-unavailable") == "foo");
            assert(plugin.cancelSelectionTarget("probe-unavailable"));
        }
        {
            RecordingInputContext noPrimary(instance.inputContextManager());
            noPrimary.surroundingText().setText("bar bar", 3, 0);
            fcitx::OpenLessInputTargetContract::select(plugin, noPrimary);
            fcitx::OpenLessInputTargetContract::setPrimaryReader(
                plugin, primarySnapshot(PrimarySelectionStatus::NoSelection));
            assert(plugin.getSelectionText().empty());
            assert(plugin.captureSelectionTarget("no-primary") == "bar");
            assert(plugin.cancelSelectionTarget("no-primary"));
        }
        {
            RecordingInputContext readFailed(instance.inputContextManager());
            readFailed.surroundingText().setText("baz baz", 3, 0);
            fcitx::OpenLessInputTargetContract::select(plugin, readFailed);
            fcitx::OpenLessInputTargetContract::setPrimaryReader(
                plugin, primarySnapshot(PrimarySelectionStatus::ReadFailed, std::string(),
                                       "text/plain (read timed out)"));
            assert(plugin.captureSelectionTarget("read-failed") == "baz");
            assert(plugin.cancelSelectionTarget("read-failed"));
        }
        {
            RecordingInputContext x11Context(instance.inputContextManager());
            fcitx::OpenLessInputTargetContract::select(plugin, x11Context);
            fcitx::OpenLessInputTargetContract::setPrimaryReader(
                plugin, primarySnapshot(PrimarySelectionStatus::Unsupported, std::string(),
                                        "WAYLAND_DISPLAY is not set"));
            fcitx::OpenLessInputTargetContract::setSelectionCacheReader(plugin,
                                                                        "cached primary");
            assert(plugin.captureSelectionTarget("cache-fallback") == "cached primary");
            assert(plugin.cancelSelectionTarget("cache-fallback"));
            assert(plugin.getSelectionText() == "cached primary");
        }
        {
            RecordingInputContext conclusive(instance.inputContextManager());
            fcitx::OpenLessInputTargetContract::select(plugin, conclusive);
            fcitx::OpenLessInputTargetContract::setSelectionCacheReader(plugin,
                                                                        "cached primary");
            fcitx::OpenLessInputTargetContract::setPrimaryReader(
                plugin, primarySnapshot(PrimarySelectionStatus::NoSelection, std::string(),
                                        "no primary selection"));
            assert(plugin.captureSelectionTarget("no-selection-no-cache").empty());
            assert(plugin.getSelectionText().empty());
            fcitx::OpenLessInputTargetContract::setPrimaryReader(
                plugin, primarySnapshot(PrimarySelectionStatus::NoText, std::string(),
                                        "image/png"));
            assert(plugin.captureSelectionTarget("no-text-no-cache").empty());
            assert(plugin.getSelectionText().empty());
        }
        assert(openless_selection::chooseSelectionSource(
                   primarySnapshot(PrimarySelectionStatus::Text, std::string()),
                   "surrounding text")
                   .text == "surrounding text");
        assert(openless_selection::chooseSelectionSource(
                   primarySnapshot(PrimarySelectionStatus::NoText),
                   "surrounding text")
                   .text.empty());
    }
    std::filesystem::remove_all(config);
}
