// The input context, its surrounding text and the commit live on the Fcitx
// event loop. Never carry a client pointer across a focus transition.
#include <fcitx/addonfactory.h>
#include <fcitx/addoninstance.h>
#include <fcitx/addonmanager.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/instance.h>
#include <fcitx-module/dbus/dbus_public.h>
#include <fcitx-utils/dbus/bus.h>
#include <fcitx-utils/dbus/objectvtable.h>
#include <fcitx-utils/dbus/servicewatcher.h>
#include <utility>
#include <fcitx-utils/handlertable.h>
#include <fcitx-utils/utf8.h>
#include <algorithm>
#include <memory>
#include <optional>
#include <string>
#include <unordered_map>
#include <vector>

namespace fcitx {
namespace {
struct Range {
    std::string text;
    size_t cursor;
    size_t anchor;

    bool operator==(const Range& rhs) const {
        return cursor == rhs.cursor && anchor == rhs.anchor && text == rhs.text;
    }

    static std::optional<Range> read(InputContext *input) {
        const auto &value = input->surroundingText();
        if (!value.isValid() || value.text().size() > 1024 * 1024) return {};
        const auto count = utf8::lengthValidated(value.text());
        if (count == utf8::INVALID_LENGTH || value.cursor() > count || value.anchor() > count) return {};
        return Range{value.text(), size_t(value.cursor()), size_t(value.anchor())};
    }

    Range replacing(const std::string& insertion, size_t length) const {
        auto first = std::min(cursor, anchor), last = std::max(cursor, anchor);
        auto left = utf8::nextNChar(text.begin(), first);
        auto right = utf8::nextNChar(text.begin(), last);
        auto updated = std::string(text.begin(),left) + insertion + std::string(right,text.end());
        return {std::move(updated), first + length, first + length};
    }
};

struct Lease {
    InputContext *input;
    std::string sender;
    Range original;
    std::string selection;
    std::optional<Range> expected;
    size_t count = 0;
    bool restored = false;
};
}

class OpenLessInput final : public AddonInstance, public dbus::ObjectVTable<OpenLessInput> {
    Instance *host;
    std::unordered_map<std::string, Lease> tickets;
    std::string owner;
    std::unique_ptr<dbus::ServiceWatcher> names;
    std::unique_ptr<dbus::ServiceWatcherEntry> client;

    bool authorized() {
        return !owner.empty() && currentMessage()->sender()==owner;
    }
    std::vector<std::unique_ptr<HandlerTableEntry<EventHandler>>> observers;

    InputContext *focused() {
        InputContext *only = nullptr;
        size_t count = 0;
        host->inputContextManager().foreachFocused([&](InputContext *field) {
            only = field;
            ++count;
            return count < 2;
        });
        if (count != 1 || !only || !only->hasFocus() ||
            only->capabilityFlags().testAny(CapabilityFlag::PasswordOrSensitive)) return nullptr;
        return only;
    }

    Lease *lookup(const std::string& token) {
        auto it = tickets.find(token);
        if (!authorized() || it == tickets.end() || it->second.sender != currentMessage()->sender() ||
            it->second.input != focused()) return nullptr;
        return &it->second;
    }

public:
    explicit OpenLessInput(Instance *instance) : host(instance) {
        auto *module = host->addonManager().addon("dbus", true);
        if (!module) return;
        auto *connection = module->call<IDBusModule::bus>();
        if (!connection || !connection->addObjectVTable("/openless", "org.fcitx.Fcitx.OpenLess1", *this)) return;
        names=std::make_unique<dbus::ServiceWatcher>(*connection);
        client=names->watchService("com.openless.app.Input",
            [this](const std::string&,const std::string&,const std::string& next) {
                if (owner!=next) tickets.clear();
                owner=next;
            });
        for (auto type : {EventType::InputContextFocusOut, EventType::InputContextDestroyed,
                          EventType::InputContextCapabilityChanged}) {
            observers.emplace_back(host->watchEvent(type, EventWatcherPhase::Default, [this](Event &event) {
                auto *field = static_cast<InputContextEvent&>(event).inputContext();
                for (auto it=tickets.begin(); it!=tickets.end();) {
                    if (it->second.input==field) it=tickets.erase(it);
                    else ++it;
                }
            }));
        }
    }

    std::string program() {
        if (!authorized()) return {};
        auto *field = focused();
        return field ? field->program() : "";
    }

    int32_t capture(const std::string& token) {
        if (!authorized()) return 0;
        auto *input = focused();
        if (!input || token.empty() || token.size()>128 || tickets.size()>=32) return 0;
        auto position = Range::read(input);
        if (!position) return -1;
        auto selected = input->surroundingText().selectedText();
        Lease lease{input, currentMessage()->sender(), *position, selected, std::nullopt};
        return tickets.emplace(token,std::move(lease)).second ? 2 : 0;
    }

    std::string identity(const std::string& token) {
        auto *lease=lookup(token);
        return lease ? lease->input->program() : "";
    }

    std::string surrounding(const std::string& token) {
        auto *lease=lookup(token);
        if (!lease) return {};
        auto current=Range::read(lease->input);
        if (!current) return {};
        constexpr char delimiter=31;
        return std::string("1") + delimiter + lease->input->program() + delimiter +
               std::to_string(current->cursor) + delimiter + std::to_string(current->anchor) +
               delimiter + current->text;
    }

    std::string selected(const std::string& token) {
        auto *lease=lookup(token);
        if (!lease || lease->expected) return {};
        auto current=Range::read(lease->input);
        return current && *current==lease->original ? lease->selection : "";
    }

    int32_t apply(const std::string& token, const std::string& source, const std::string& replacement) {
        auto *lease=lookup(token);
        if (!lease || lease->expected || lease->selection!=source) return 0;
        auto current=Range::read(lease->input);
        if (!current || !(*current==lease->original)) return 0;
        if (replacement.empty() || replacement.size()>256*1024) return -1;
        auto count=utf8::lengthValidated(replacement);
        if (count==utf8::INVALID_LENGTH) return -1;
        lease->expected=current->replacing(replacement,count);
        lease->count=count;
        lease->input->commitString(replacement);
        return 1;
    }

    int32_t insert(const std::string& token, const std::string& text) {
        return apply(token, "", text);
    }

    bool undo(const std::string& token) {
        auto *lease=lookup(token);
        if (!lease || !lease->expected || lease->restored) return false;
        auto current=Range::read(lease->input);
        if (!current || !(*current==*lease->expected)) return false;
        lease->restored=true;
        auto *input=lease->input;
        auto previous=lease->selection;
        input->deleteSurroundingText(-static_cast<int>(lease->count),static_cast<unsigned>(lease->count));
        if (!previous.empty() && input==focused()) input->commitString(previous);
        return true;
    }

    bool release(const std::string& token) {
        auto it=tickets.find(token);
        if (!authorized() || it==tickets.end() || it->second.sender!=currentMessage()->sender()) return false;
        tickets.erase(it);
        return true;
    }
    bool releaseSelection(const std::string& token) { return release(token); }

    FCITX_OBJECT_VTABLE_METHOD(program,"GetFocusedInputProgram","","s");
    FCITX_OBJECT_VTABLE_METHOD(capture,"CaptureFocusedDictationTarget","s","i");
    FCITX_OBJECT_VTABLE_METHOD(identity,"DictationTargetProgram","s","s");
    FCITX_OBJECT_VTABLE_METHOD(surrounding,"DictationTargetSurrounding","s","s");
    FCITX_OBJECT_VTABLE_METHOD(selected,"CaptureFocusedSelectionTarget","s","s");
    FCITX_OBJECT_VTABLE_METHOD(apply,"ApplyFocusedSelectionTarget","sss","i");
    FCITX_OBJECT_VTABLE_METHOD(insert,"CommitDictationTarget","ss","i");
    FCITX_OBJECT_VTABLE_METHOD(undo,"RevertSelectionTarget","s","b");
    FCITX_OBJECT_VTABLE_METHOD(release,"CancelDictationTarget","s","b");
    FCITX_OBJECT_VTABLE_METHOD(releaseSelection,"CancelSelectionTarget","s","b");
};

class InputFactory final : public AddonFactory {
public:
    AddonInstance *create(AddonManager *manager) override {
        return new OpenLessInput(manager->instance());
    }
};
}
FCITX_ADDON_FACTORY(fcitx::InputFactory);
