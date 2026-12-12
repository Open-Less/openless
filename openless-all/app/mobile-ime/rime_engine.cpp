#include "rime_engine.h"
#include <rime_api.h>
// Pinned librime 1.17.0 C++ ABI; menu materialization never selects/commits.
#include <rime/service.h>
#include <rime/context.h>
#include <rime/candidate.h>
#include <boost/uuid/detail/sha1.hpp>
#include <iomanip>
#include <array>
#include <sys/stat.h>
#include <sstream>
#include "rime_levers_api.h"
#include <atomic>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <map>
#include <limits>
#include <mutex>
#include <set>
#include <stdexcept>
#include <string>
#if defined(OPENLESS_PREDICT) || defined(OPENLESS_PREDICT_DB)
#include <rime/common.h>
#include "predict_db.h"
#endif

void rime_require_module_levers();
#ifdef OPENLESS_OCTAGRAM
void rime_require_module_octagram();
#endif

namespace {
// Pinyin schemas; stroke and melt_eng are added when OPENLESS_PREDICT is defined.
const char* const kPinyinSchemas[] = {
    "openless_pinyin_private", "openless_pinyin_learning",
#ifdef OPENLESS_PREDICT
    "stroke", "melt_eng",
#endif
};
const char* const kUserDict = "pinyin_simp";
std::mutex mutex;
RimeApi* api = nullptr;
bool exact_ready = false;
std::set<std::string> wubi_ready;
std::string shared_dir, user_dir;
OpenlessRimeAcquire resource_acquire = nullptr;
OpenlessRimeRelease resource_release = nullptr;
uint64_t resource_generation = 0;
std::atomic<uint64_t> retire_generation{0};
size_t resource_bytes = 0;
OpenlessRimeIdentity identity_sink = nullptr;
std::string resource_digest;
void publish_identity();
struct Session {
    std::string pending, batch_input, batch_schema;
    unsigned long revision = 0;
    bool learning = false;
    const void* resources = nullptr;
};
std::map<RimeSessionId, Session> sessions;
#if defined(OPENLESS_PREDICT) || defined(OPENLESS_PREDICT_DB)
std::unique_ptr<rime::PredictDb> prediction;
void retire_prediction() { prediction.reset(); }
#else
void retire_prediction() {}
#endif
void retire_if_idle() {
    if (api && sessions.empty() && retire_generation.load() == resource_generation) {
        retire_prediction();
        api->finalize(); api = nullptr; exact_ready = false; wubi_ready.clear();
        publish_identity();
    }
}
void retire_resources(uint64_t generation) {
    // Called from Registry trim/drop. Never block on Rime while holding Registry locks:
    // Rime's serialized domain may itself be acquiring a Registry lease.
    auto previous = retire_generation.load();
    while (previous < generation && !retire_generation.compare_exchange_weak(previous, generation)) {}
    std::unique_lock<std::mutex> lock(mutex, std::try_to_lock);
    if (lock.owns_lock()) retire_if_idle();
}
using FileStamp = std::array<uint64_t, 7>;
FileStamp file_stamp(const std::filesystem::path& path) {
    struct stat st{};
    if (::stat(path.c_str(), &st) || !S_ISREG(st.st_mode)) throw std::runtime_error("Invalid Rime asset");
    return {uint64_t(st.st_dev), uint64_t(st.st_ino), uint64_t(st.st_size), uint64_t(st.st_ctim.tv_sec),
            uint64_t(st.st_ctim.tv_nsec), uint64_t(st.st_mtim.tv_sec), uint64_t(st.st_mtim.tv_nsec)};
}
std::string verified_digest(const std::filesystem::path& path) {
    static std::mutex install_lock;
    static std::map<std::filesystem::path, std::pair<FileStamp, std::string>> manifest;
    std::lock_guard<std::mutex> guard(install_lock);
    const auto stamp = file_stamp(path);
    auto it = manifest.find(path);
    if (it != manifest.end() && it->second.first == stamp) return it->second.second;
    boost::uuids::detail::sha1 hash;
    std::ifstream in(path, std::ios::binary);
    char buffer[65536];
    while (in.read(buffer, sizeof(buffer)) || in.gcount()) hash.process_bytes(buffer, in.gcount());
    if (!in.eof() || in.bad() || file_stamp(path) != stamp) throw std::runtime_error("Rime asset changed");
    unsigned int digest[5]; hash.get_digest(digest);
    std::ostringstream hex; hex << std::hex << std::setfill('0');
    for (auto word : digest) hex << std::setw(8) << word;
    if (manifest.size() >= 512) manifest.clear();
    manifest[path] = {stamp, hex.str()};
    return hex.str();
}
void new_resource_generation() {
    if (resource_generation == std::numeric_limits<uint64_t>::max()) throw std::runtime_error("Rime resource generation exhausted");
    size_t next_bytes = 0;
    // These are native-owned mappings; do NOT mmap/copy a second Rust view. Account installed
    // main-resource FILE lengths only (not RSS/PSS, and not mutable user dictionaries).
    for (const auto& directory : {shared_dir, shared_dir + "/build", user_dir + "/build"}) {
        if (!std::filesystem::is_directory(directory)) continue;
        for (const auto& entry : std::filesystem::directory_iterator(directory)) {
            const auto name = entry.path().filename().string();
            if (entry.is_regular_file() && (entry.path().extension() == ".gram" ||
                name.find(".table.bin") != std::string::npos || name.find(".prism.bin") != std::string::npos ||
                name.find(".reverse.bin") != std::string::npos)) {
                const auto size = entry.file_size();
                if (size > std::numeric_limits<size_t>::max() - next_bytes)
                    throw std::runtime_error("Rime resource size overflow");
                next_bytes += size;
            }
        }
    }
    if (!next_bytes) next_bytes = 1;
    // Content identity, NOT Registry epoch. Exclude mutable user dictionaries.
    std::map<std::string, std::filesystem::path> files;
    for (const auto& root : {shared_dir, user_dir + "/build"}) {
        if (!std::filesystem::is_directory(root)) continue;
        for (const auto& entry : std::filesystem::recursive_directory_iterator(root)) {
            if (!entry.is_regular_file()) continue;
            const auto name = entry.path().filename().string();
            if (entry.path().extension() == ".bin" || entry.path().extension() == ".gram" ||
                (root == shared_dir && name.find(".schema.yaml") != std::string::npos &&
                 entry.path().parent_path().filename() != "build"))
                files[(root == shared_dir ? "shared/" : "build/") +
                    std::filesystem::relative(entry.path(), root).generic_string()] = entry.path();
        }
    }
    // Compiled YAML contains volatile deploy timestamps; hash the effective exact schema
    // SOURCE instead. Compiled table/prism bytes remain covered in full.
    if (exact_ready) files["schema/openless_pinyin_exact.schema.yaml"] = user_dir + "/openless_pinyin_exact.schema.yaml";
    boost::uuids::detail::sha1 hash;
    for (const auto& [name, path] : files) {
        hash.process_bytes(name.data(), name.size()); hash.process_byte(0);
        const auto size = std::filesystem::file_size(path);
        for (int shift = 0; shift < 64; shift += 8) hash.process_byte((size >> shift) & 255);
        const auto digest = verified_digest(path);
        hash.process_bytes(digest.data(), digest.size());
    }
    unsigned int digest[5]; hash.get_digest(digest);
    std::ostringstream hex; hex << std::hex << std::setfill('0');
    for (auto word : digest) hex << std::setw(8) << word;
    resource_digest = hex.str();
    resource_bytes = next_bytes;
    ++resource_generation;
    retire_prediction();
    publish_identity();
}
const void* acquire_resources() {
    if (!resource_acquire || !resource_release) throw std::runtime_error("Rime resource Registry not bound");
    const auto* lease = resource_acquire(resource_generation, resource_bytes, retire_resources);
    if (!lease) throw std::runtime_error("Rime resource Registry admission failed");
    // A required load can race pressure after the entry-boundary idle check. Its fresh lease
    // cancels retirement requested for the now-expired owner of this SAME epoch.
    auto retired = resource_generation;
    retire_generation.compare_exchange_strong(retired, 0);
    return lease;
}
std::string quote(const std::string& value) {
    std::string out = "\"";
    const char* hex = "0123456789abcdef";
    for (unsigned char c : value) {
        if (c == '"' || c == '\\') { out += '\\'; out += c; }
        else if (c < 32) { out += "\\u00"; out += hex[c >> 4]; out += hex[c & 15]; }
        else out += c;
    }
    return out + "\"";
}
std::string runtime_identity() {
    return std::string("{\"available\":") + (api ? "true" : "false") +
        ",\"revision\":" + quote(rime_get_api()->get_version()) +
        ",\"schema\":" + (api && exact_ready ? quote("openless_pinyin_exact") : "null") +
        ",\"resource_digest\":" + (api ? quote("sha1:" + resource_digest) : "null") +
        ",\"candidate_query\":\"librime-1.17.0-cxx-span-v1\"}";
}
void publish_identity() { if (identity_sink) identity_sink(runtime_identity().c_str()); }
std::string snapshot(RimeSessionId id, bool expanded = false, int offset = 0, int limit = 64) {
    auto& session = sessions.at(id);
    RimeCommit commit{};
    RIME_STRUCT_INIT(RimeCommit, commit);
    if (api->get_commit(id, &commit)) {
        if (commit.text) session.pending += commit.text;
        api->free_commit(&commit);
    }
    RimeContext context{};
    RIME_STRUCT_INIT(RimeContext, context);
    if (!api->get_context(id, &context)) throw std::runtime_error("Rime context unavailable");
    std::string out = "{\"ok\":true,\"session\":" + quote(std::to_string(id)) +
        ",\"learning\":" + (session.learning ? "true" : "false") +
        ",\"revision\":" + std::to_string(session.revision) +
        ",\"commit\":" + quote(session.pending) +
        ",\"input\":" + quote(api->get_input(id) ? api->get_input(id) : "") +
        ",\"preedit\":" + quote(context.composition.preedit ? context.composition.preedit : "") +
        ",\"page\":" + std::to_string(context.menu.page_no) +
        ",\"hasNext\":" + (context.menu.is_last_page ? "false" : "true") + ",\"candidates\":[";
    std::string comments = "[";
    std::string structured = "[";
    auto append_structured = [&](const RimeCandidate& candidate, int index) {
        if (structured.size() > 1) structured += ',';
        const auto native = rime::Service::instance().GetSession(id);
        const auto& composition = native->context()->composition();
        const auto actual = composition.empty() ? nullptr : composition.back().GetCandidateAt(index);
        const bool known = actual && actual->text() == (candidate.text ? candidate.text : "");
        const bool full = known && actual->start() == 0 && actual->end() == native->context()->input().size();
        const auto identity = std::to_string(id) + ":" + std::to_string(session.revision) + ":" + std::to_string(index);
        structured += "{\"text\":" + quote(candidate.text ? candidate.text : "") +
            ",\"comment\":" + quote(candidate.comment ? candidate.comment : "") +
            ",\"index\":" + std::to_string(index) +
            ",\"revision\":" + std::to_string(session.revision) +
            ",\"identity\":" + quote(identity) +
            ",\"source\":" + (known ? quote(actual->type()) : "null") +
            ",\"consumeStart\":" + (known ? std::to_string(actual->start()) : "null") +
            ",\"consumeEnd\":" + (known ? std::to_string(actual->end()) : "null") +
            ",\"fullConsumption\":" + (full ? "true" : "false") + "}";
    };
    bool more = !context.menu.is_last_page;
    if (expanded) {
        RimeCandidateListIterator iterator{};
        more = false;
        if (api->candidate_list_from_index(id, &iterator, offset)) {
            int count = 0;
            while (count < limit && api->candidate_list_next(&iterator)) {
                if (count++) { out += ','; comments += ','; }
                out += quote(iterator.candidate.text ? iterator.candidate.text : "");
                comments += quote(iterator.candidate.comment ? iterator.candidate.comment : "");
                append_structured(iterator.candidate, offset + count - 1);
            }
            more = count == limit && api->candidate_list_next(&iterator);
            api->candidate_list_end(&iterator);
        }
    } else {
        for (int i = 0; i < context.menu.num_candidates; ++i) {
            if (i) { out += ','; comments += ','; }
            out += quote(context.menu.candidates[i].text ? context.menu.candidates[i].text : "");
            comments += quote(context.menu.candidates[i].comment ? context.menu.candidates[i].comment : "");
            append_structured(context.menu.candidates[i], context.menu.page_no * context.menu.page_size + i);
        }
    }
    out += "],\"structuredCandidates\":" + structured + "],\"comments\":" + comments + "],\"candidateOffset\":" + std::to_string(expanded ? offset : context.menu.page_no * context.menu.page_size) +
        ",\"candidateHasNext\":" + (more ? "true" : "false") + "}";
    api->free_context(&context);
    return out;
}
void deploy_pinyin_schemas(RimeApi* target) {
    for (const auto* name : kPinyinSchemas) {
        const auto schema = shared_dir + "/" + name + ".schema.yaml";
        if (!target->deploy_schema(schema.c_str())) throw std::runtime_error("Rime schema deployment failed");
    }
}
void destroy_all_sessions() {
    for (const auto& entry : sessions) {
        api->destroy_session(entry.first);
        if (entry.second.resources) resource_release(entry.second.resources);
    }
    sessions.clear();
}
RimeLeversApi* levers() {
    auto* module = api->find_module("levers");
    auto* levers = module && module->get_api ? reinterpret_cast<RimeLeversApi*>(module->get_api()) : nullptr;
    if (!levers) throw std::runtime_error("Rime user dictionary tools unavailable");
    return levers;
}
std::string request(const std::string& op, const std::string& handle, const std::string& arg) {
    if (op == "trim_prediction") { retire_prediction(); return "{\"ok\":true}"; }
    if (op == "identity") return "{\"ok\":true,\"rime\":" + runtime_identity() + "}";
    if (op == "initialize") {
        if (api) {
            if (shared_dir != handle || user_dir != arg) throw std::runtime_error("Rime already initialized with another profile");
            return "{\"ok\":true}";
        }
        if (handle.empty() || arg.empty()) throw std::runtime_error("Rime data directories required");
        shared_dir = handle; user_dir = arg;
        std::filesystem::create_directories(user_dir);
        auto candidate = rime_get_api();
        if (!candidate->get_version || std::string(candidate->get_version()) != "1.17.0")
            throw std::runtime_error("Candidate span binding requires pinned librime 1.17.0");
        RimeTraits traits{};
        RIME_STRUCT_INIT(RimeTraits, traits);
        traits.shared_data_dir = shared_dir.c_str(); traits.user_data_dir = user_dir.c_str();
        traits.distribution_name = "OpenLess"; traits.distribution_code_name = "openless";
        traits.distribution_version = "1.17.0"; traits.app_name = "rime.openless";
#ifdef OPENLESS_OCTAGRAM
        rime_require_module_octagram();
        static const char* modules[] = {"default", "octagram", nullptr};
        traits.modules = modules;
#endif
        candidate->setup(&traits);
        candidate->initialize(&traits);
        if (candidate->start_maintenance(True)) candidate->join_maintenance_thread();
        try { deploy_pinyin_schemas(candidate); }
        catch (...) { candidate->finalize(); throw; }
        // Run installation_update twice on a fresh profile to point sync dir into user data dir.
        candidate->run_task("installation_update");
        api = candidate;
        // Registry keeps an idle cache reference; live sessions hold their own Arc leases.
        try {
            rime_require_module_levers();
            new_resource_generation();
            resource_release(acquire_resources());
        } catch (...) {
            api->finalize(); api = nullptr; exact_ready = false; wubi_ready.clear();
            throw;
        }
        return "{\"ok\":true}";
    }
    if (!api) {
        if (shared_dir.empty() || user_dir.empty()) throw std::runtime_error("Rime is not initialized");
        request("initialize", shared_dir, user_dir); // idle-pressure retirement is transparent to hosts
    }
#if defined(OPENLESS_PREDICT) || defined(OPENLESS_PREDICT_DB)
    if (op == "predict") {
        if (!prediction) prediction = [] {
            const auto path = rime::path{shared_dir.c_str()} / "predict.db";
            auto result = std::make_unique<rime::PredictDb>(rime::path{path});
            if (!result->Load()) result.reset();
            return result;
        }();
        std::string response = "{\"ok\":true,\"candidates\":[";
        const auto& db = prediction;
        if (db && arg.size() <= 32) {
            for (size_t start = 0; start < arg.size(); ++start) {
                if ((static_cast<unsigned char>(arg[start]) & 0xC0) == 0x80) continue;
                const auto* entries = db->Lookup(arg.substr(start));
                if (!entries) continue;
                for (size_t i = 0; i < entries->size && i < 32; ++i) {
                    if (i) response += ',';
                    response += quote(db->GetEntryText(entries->begin()[i]));
                }
                break;
            }
        }
        return response + "]}";
    }
#endif
    if (op == "redeploy") {
        destroy_all_sessions();
        for (const auto* name : kPinyinSchemas) {
            std::error_code ignored;
            std::filesystem::remove(user_dir + "/build/" + name + ".schema.yaml", ignored);
        }
        deploy_pinyin_schemas(api);
        exact_ready = false;
        wubi_ready.clear();
        new_resource_generation();
        resource_release(acquire_resources());
        return "{\"ok\":true}";
    }
    if (op == "user_dict_export") {
        if (arg.empty()) throw std::runtime_error("Export path required");
        destroy_all_sessions();
        if (!std::filesystem::exists(user_dir + "/" + kUserDict + ".userdb"))
            return "{\"ok\":true,\"exported\":false}";
        char sync_dir[1024] = {0};
        api->get_user_data_sync_dir(sync_dir, sizeof(sync_dir));
        if (!std::filesystem::path(sync_dir).is_absolute()) throw std::runtime_error("Rime sync directory unavailable");
        if (!levers()->backup_user_dict(kUserDict)) throw std::runtime_error("Rime user dictionary backup failed");
        std::filesystem::copy_file(std::string(sync_dir) + "/" + kUserDict + ".userdb.txt", arg,
            std::filesystem::copy_options::overwrite_existing);
        return "{\"ok\":true,\"exported\":true}";
    }
    if (op == "user_dict_import") {
        if (arg.empty()) throw std::runtime_error("Import path required");
        destroy_all_sessions();
        // Merges like Rime's own sync: the larger commit count and weight win.
        if (!levers()->restore_user_dict(arg.c_str())) throw std::runtime_error("Rime user dictionary import failed");
        return "{\"ok\":true}";
    }
    if (op == "create" || op == "create_exact" || op == "create_wubi") {
        bool resources_changed = false;
        if (op == "create_wubi") {
            if (arg != "wubi86" && arg != "wubi98") throw std::runtime_error("Invalid Wubi schema");
            // Lazy deployment keeps legacy startup and its schema list untouched.
            if (!wubi_ready.count(arg)) {
                const auto path = shared_dir + "/openless_" + arg + ".schema.yaml";
                if (!api->deploy_schema(path.c_str())) throw std::runtime_error("Wubi schema unavailable");
                wubi_ready.insert(arg);
                resources_changed = true;
            }
        }
        if (op == "create_exact" && !exact_ready) {
            // Live-only schema: legacy private/learning schemas may carry user fuzzy patches.
            // Deploy lazily so default/legacy startup and public dictionary selection are unchanged.
            const auto path = user_dir + "/openless_pinyin_exact.schema.yaml";
            std::string schema = R"YAML(schema:
  schema_id: openless_pinyin_exact
  name: OpenLess live exact
  version: '1'
engine:
  processors: [speller, selector, express_editor]
  segmentors: [abc_segmentor, fallback_segmentor]
  translators: [script_translator]
  filters: [uniquifier]
speller:
  alphabet: abcdefghijklmnopqrstuvwxyz
  delimiter: " '"
translator:
  dictionary: rime_ice
  prism: openless_pinyin_exact
  enable_user_dict: false
  contextual_suggestions: false
  enable_sentence: true
  enable_completion: false
  enable_word_completion: false
  enable_correction: false
)YAML";
#ifdef OPENLESS_OCTAGRAM
            // Only the actor's exact decoder opts into offline sentence scoring. Legacy
            // schemas have no grammar section; the guarded plugin returns nullptr there.
            if (std::filesystem::is_regular_file(shared_dir + "/wanxiang-lts-zh-hans.gram")) {
                schema += "grammar:\n  language: wanxiang-lts-zh-hans\n"
                          "  collocation_max_length: 5\n  collocation_min_length: 2\n";
            }
#endif
            std::ofstream out(path, std::ios::trunc); out << schema; out.close();
            if (!out || !api->deploy_schema(path.c_str())) throw std::runtime_error("Live exact schema unavailable");
            exact_ready = true;
            resources_changed = true;
        }
        // Schema deployment can replace compiled main resources. Never reuse its old epoch.
        if (resources_changed) new_resource_generation();
        auto lease = acquire_resources();
        auto id = api->create_session();
        if (!id) { resource_release(lease); throw std::runtime_error("Rime session creation failed"); }
        const std::string schema = op == "create_wubi" ? "openless_" + arg
                                 : op == "create_exact" ? "openless_pinyin_exact"
                                 : arg == "learning" ? "openless_pinyin_learning"
                                 : arg == "stroke"   ? "stroke"
                                 : arg == "english"  ? "melt_eng"
                                                     : "openless_pinyin_private";
        if (!api->select_schema(id, schema.c_str())) {
            api->destroy_session(id);
            resource_release(lease);
            throw std::runtime_error("Rime schema unavailable: " + schema);
        }
        api->set_option(id, "ascii_mode", False);
        Session session;
        session.learning = arg == "learning";
        session.resources = lease;
        sessions.emplace(id, session);
        return snapshot(id);
    }
    size_t consumed = 0;
    auto id = static_cast<RimeSessionId>(std::stoull(handle, &consumed));
    if (consumed != handle.size() || !sessions.count(id) || !api->find_session(id))
        throw std::runtime_error("Rime session is stale");
    if (op == "destroy") {
        const auto* lease = sessions.at(id).resources;
        api->destroy_session(id); sessions.erase(id); resource_release(lease); return "{\"ok\":true}";
    }
    auto& session = sessions.at(id);
    if (op == "state_light") {
        const auto* input = api->get_input(id);
        return "{\"ok\":true,\"session\":" + quote(handle) +
            ",\"input\":" + quote(input ? input : "") + ",\"commit\":" + quote(session.pending) +
            ",\"caret\":" + std::to_string(api->get_caret_pos(id)) +
            ",\"revision\":" + std::to_string(session.revision) + "}";
    }
    if (op == "decode_batch" || op == "decode_append") {
        const auto separator = arg.find('\n');
        const std::string previous = op == "decode_append" && separator != std::string::npos ? arg.substr(0, separator) : "";
        const std::string input = op == "decode_append" && separator != std::string::npos ? arg.substr(separator + 1) : arg;
        // One private-session pass, no per-key JSON snapshots or per-candidate selection.
        // Never use a learning session for read-only preview.
        if (session.learning || input.empty() || input.size() > 128 ||
            input.find_first_not_of("abcdefghijklmnopqrstuvwxyz'") != std::string::npos)
            throw std::runtime_error("Invalid private decode batch");
        char schema[256] = {};
        const bool known_schema = api->get_current_schema(id, schema, sizeof(schema));
        const auto native = rime::Service::instance().GetSession(id);
        const char* raw = api->get_input(id);
        const bool append = known_schema && !previous.empty() && session.pending.empty() &&
            session.batch_input == previous && session.batch_schema == schema && raw && previous == raw &&
            native && native->context()->caret_pos() == previous.size() &&
            input.size() > previous.size() && input.compare(0, previous.size(), previous) == 0;
        const size_t start = append ? previous.size() : 0;
        // Invalidate before mutating; any exception or non-batch operation forces replay.
        session.batch_input.clear(); session.batch_schema.clear();
        if (!append) api->clear_composition(id);
        session.pending.clear();
        ++session.revision;
        for (unsigned char c : input.substr(start)) {
            api->process_key(id, c, 0);
            RimeCommit commit{};
            RIME_STRUCT_INIT(RimeCommit, commit);
            if (api->get_commit(id, &commit)) {
                api->free_commit(&commit);
                api->clear_composition(id);
                throw std::runtime_error("Batch decode unexpectedly committed");
            }
        }
        auto result = snapshot(id, true, 0, 16);
        raw = api->get_input(id);
        if (known_schema && session.pending.empty() && raw && input == raw) {
            session.batch_input = input; session.batch_schema = schema;
        }
        return result;
    }
    if (op != "state" && op != "candidates") {
        session.batch_input.clear(); session.batch_schema.clear();
    }
    int candidate_offset = 0;
    int candidate_limit = 64;
    if (op == "candidates" && !arg.empty()) {
        const auto separator = arg.find('@');
        if (separator == std::string::npos) throw std::runtime_error("Rime candidate revision required");
        size_t n = 0, r = 0;
        const auto offset = std::stoul(arg.substr(0, separator), &n);
        const auto revision = std::stoul(arg.substr(separator + 1), &r);
        if (n != separator || r != arg.size() - separator - 1 || revision != session.revision ||
            offset > static_cast<unsigned long>(std::numeric_limits<int>::max()))
            throw std::runtime_error("Rime candidate range is stale or invalid");
        candidate_offset = static_cast<int>(offset);
        candidate_limit = 32;
    }
    if (op == "ack") session.pending.clear();
    else if (op == "clear") { api->clear_composition(id); session.pending.clear(); }
    else if (op != "state" && op != "candidates") {
        if (!session.pending.empty()) throw std::runtime_error("Rime commit requires acknowledgement");
        if (op == "key" || op == "key_light") {
            size_t n = 0; auto key = std::stoi(arg, &n);
            if (n != arg.size()) throw std::runtime_error("Invalid Rime key");
            api->process_key(id, key, 0);
        } else if (op == "external") {
            const auto separator = arg.find('@');
            if (separator == std::string::npos) throw std::runtime_error("External candidate revision required");
            size_t n = 0;
            const auto revision = std::stoul(arg.substr(0, separator), &n);
            const auto text = arg.substr(separator + 1);
            if (n != separator || revision != session.revision || text.empty() || text.size() > 512 ||
                text.find_first_of("\r\n\t") != std::string::npos)
                throw std::runtime_error("External candidate is stale or invalid");
            api->clear_composition(id);
            session.pending = text;
        } else if (op == "confirm") {
            api->commit_composition(id);
        } else if (op == "select" || op == "select_absolute") {
            const auto separator = arg.find('@');
            if (separator == std::string::npos) throw std::runtime_error("Rime candidate revision required");
            size_t n = 0; auto index = std::stoul(arg.substr(0, separator), &n);
            size_t r = 0; auto revision = std::stoul(arg.substr(separator + 1), &r);
            if (n != separator || r != arg.size() - separator - 1 || revision != session.revision ||
                !(op == "select_absolute" ? api->select_candidate(id, index) : api->select_candidate_on_current_page(id, index)))
                throw std::runtime_error("Rime candidate is stale");
        } else if (op == "delete_candidate") {
            const auto separator = arg.find('@');
            if (separator == std::string::npos) throw std::runtime_error("Rime candidate revision required");
            size_t n = 0; auto index = std::stoul(arg.substr(0, separator), &n);
            size_t r = 0; auto revision = std::stoul(arg.substr(separator + 1), &r);
            if (n != separator || r != arg.size() - separator - 1 || revision != session.revision ||
                !api->delete_candidate(id, index))
                throw std::runtime_error("Rime candidate cannot be deleted");
        } else throw std::runtime_error("Unknown Rime operation");
    }
    if (op != "state" && op != "candidates") ++session.revision;
    if (op == "key_light") {
        RimeCommit commit{};
        RIME_STRUCT_INIT(RimeCommit, commit);
        if (api->get_commit(id, &commit)) {
            if (commit.text) session.pending += commit.text;
            api->free_commit(&commit);
        }
        return request("state_light", handle, "");
    }
    return snapshot(id, op == "candidates", candidate_offset, candidate_limit);
}
}
extern "C" void openless_rime_bind_identity(OpenlessRimeIdentity sink) {
    std::lock_guard<std::mutex> lock(mutex);
    identity_sink = sink; publish_identity();
}
extern "C" void openless_rime_bind_resources(OpenlessRimeAcquire acquire, OpenlessRimeRelease release) {
    std::lock_guard<std::mutex> lock(mutex);
    if (!resource_acquire && acquire && release) { resource_acquire = acquire; resource_release = release; }
}
extern "C" char* openless_rime_request(const char* operation, const char* session, const char* argument) {
    std::string response;
    try {
        // Prime the immutable installation before entering the serialized Rime domain.
        // Deployment rechecks file identity, and verifies only new/replaced compiled assets.
        if (operation && std::strcmp(operation,"initialize") == 0 && session && *session) {
            for (const auto& entry : std::filesystem::recursive_directory_iterator(session)) {
                const auto ext = entry.path().extension();
                if (entry.is_regular_file() && (ext == ".bin" || ext == ".gram" || ext == ".yaml"))
                    verified_digest(entry.path());
            }
        }
        std::lock_guard<std::mutex> lock(mutex);
        retire_if_idle();
        response = request(operation ? operation : "", session ? session : "", argument ? argument : "");
        retire_if_idle();
    }
    catch (const std::exception& error) { response = "{\"ok\":false,\"error\":" + quote(error.what()) + "}"; }
    auto result = static_cast<char*>(std::malloc(response.size() + 1));
    if (result) std::memcpy(result, response.c_str(), response.size() + 1);
    return result;
}
extern "C" void openless_rime_free(char* response) { std::free(response); }
