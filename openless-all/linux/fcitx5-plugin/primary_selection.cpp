/*
 * SPDX-FileCopyrightText: 2025 OpenLess Contributors
 *
 * SPDX-License-Identifier: LGPL-2.1-or-later
 *
 * `primary_selection.h` 的实现：用 ext-data-control 读一次合成器上的 PRIMARY。
 *
 * 每次调用建立一条独立的 Wayland 连接（连接 + 3 次 roundtrip 约 1ms 量级），
 * 用完即断：不需要事件循环、不占用线程，也不会有"连接建立时的选区状态"
 * 与"现在的选区状态"不一致的问题。代价是每次捕获都新建连接，这远小于一次
 * 热键动作的时延预算。
 */
#include "primary_selection.h"

#include <fcntl.h>
#include <poll.h>
#include <unistd.h>

#include <algorithm>
#include <cerrno>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <string>
#include <utility>
#include <vector>

#include <wayland-client.h>

#include "ext-data-control-v1-client-protocol.h"

namespace openless_selection {

namespace {

/// KDE password-manager MIME type marking secret selections.
constexpr char kPasswordMimeType[] = "x-kde-passwordManagerHint";
constexpr char kUtf8MimeType[] = "text/plain;charset=utf-8";
constexpr char kTextMimeType[] = "text/plain";
constexpr int kPasswordHintReadTimeoutMs = 50;

/// 一次探针用到的全部 Wayland 对象；析构即清理干净。
struct ProbeConnection {
    wl_display *display = nullptr;
    wl_registry *registry = nullptr;
    ext_data_control_manager_v1 *manager = nullptr;
    wl_seat *seat = nullptr;
    ext_data_control_device_v1 *device = nullptr;
    bool deviceFinished = false;
    bool primaryEventSeen = false;
    bool hasPrimaryOffer = false;
    ext_data_control_offer_v1 *primaryOffer = nullptr;
    const std::vector<std::string> *primaryMimes = nullptr;
    std::vector<std::pair<ext_data_control_offer_v1 *, std::vector<std::string> *>>
        offers;

    ~ProbeConnection() {
        for (auto &[offer, mimes] : offers) {
            ext_data_control_offer_v1_destroy(offer);
            delete mimes;
        }
        if (device != nullptr) {
            ext_data_control_device_v1_destroy(device);
        }
        if (manager != nullptr) {
            ext_data_control_manager_v1_destroy(manager);
        }
        if (seat != nullptr) {
            wl_seat_destroy(seat);
        }
        if (registry != nullptr) {
            wl_registry_destroy(registry);
        }
        if (display != nullptr) {
            wl_display_disconnect(display);
        }
    }
};

void handleRegistryGlobal(void *data, wl_registry *registry, uint32_t name,
                          const char *interface, uint32_t version) {
    auto *probe = static_cast<ProbeConnection *>(data);
    if (std::strcmp(interface, ext_data_control_manager_v1_interface.name) == 0) {
        probe->manager = static_cast<ext_data_control_manager_v1 *>(
            wl_registry_bind(registry, name,
                             &ext_data_control_manager_v1_interface,
                             std::min<uint32_t>(version, 1)));
    } else if (std::strcmp(interface, wl_seat_interface.name) == 0) {
        if (probe->seat == nullptr) {
            probe->seat = static_cast<wl_seat *>(
                wl_registry_bind(registry, name, &wl_seat_interface,
                                 std::min<uint32_t>(version, 7)));
        }
    }
}

void handleRegistryGlobalRemove(void *, wl_registry *, uint32_t) {}

const wl_registry_listener kRegistryListener = {
    .global = handleRegistryGlobal,
    .global_remove = handleRegistryGlobalRemove,
};

void handleOfferMime(void *data, ext_data_control_offer_v1 *, const char *mimeType) {
    static_cast<std::vector<std::string> *>(data)->emplace_back(mimeType);
}

const ext_data_control_offer_v1_listener kOfferListener = {
    .offer = handleOfferMime,
};

void handleDeviceDataOffer(void *data, ext_data_control_device_v1 *,
                           ext_data_control_offer_v1 *offer) {
    auto *probe = static_cast<ProbeConnection *>(data);
    auto *mimes = new std::vector<std::string>();
    ext_data_control_offer_v1_add_listener(offer, &kOfferListener, mimes);
    probe->offers.emplace_back(offer, mimes);
}

void handleDeviceSelection(void *, ext_data_control_device_v1 *,
                           ext_data_control_offer_v1 *) {}

void handleDeviceFinished(void *data, ext_data_control_device_v1 *device) {
    auto *probe = static_cast<ProbeConnection *>(data);
    probe->deviceFinished = true;
    ext_data_control_device_v1_destroy(device);
    probe->device = nullptr;
}

void handleDevicePrimarySelection(void *data, ext_data_control_device_v1 *,
                                  ext_data_control_offer_v1 *offer) {
    auto *probe = static_cast<ProbeConnection *>(data);
    probe->primaryEventSeen = true;
    probe->hasPrimaryOffer = offer != nullptr;
    probe->primaryOffer = offer;
    probe->primaryMimes = nullptr;
    if (offer == nullptr) {
        return;
    }
    for (const auto &[recorded, mimes] : probe->offers) {
        if (recorded == offer) {
            probe->primaryMimes = mimes;
            break;
        }
    }
}

const ext_data_control_device_v1_listener kDeviceListener = {
    .data_offer = handleDeviceDataOffer,
    .selection = handleDeviceSelection,
    .finished = handleDeviceFinished,
    .primary_selection = handleDevicePrimarySelection,
};

bool containsMime(const std::vector<std::string> *mimes, const char *mime) {
    return mimes != nullptr &&
           std::find(mimes->begin(), mimes->end(), mime) != mimes->end();
}

std::string joinMimes(const std::vector<std::string> *mimes) {
    std::string joined;
    if (mimes == nullptr) {
        return joined;
    }
    for (const auto &mime : *mimes) {
        if (!joined.empty()) {
            joined += ", ";
        }
        joined += mime;
    }
    return joined;
}

constexpr size_t kMaxPrimarySelectionBytes = 512 * 1024;

/// 从管道读到 EOF；`timeoutMs` 是等待第一份数据和后续每次可读的上限。
bool readPipe(int readFd, int timeoutMs, std::string &out) {
    std::string data;
    char chunk[4096];
    const auto deadline =
        std::chrono::steady_clock::now() + std::chrono::milliseconds(timeoutMs);
    for (;;) {
        const auto remaining = std::chrono::duration_cast<std::chrono::milliseconds>(
                                   deadline - std::chrono::steady_clock::now())
                                   .count();
        if (remaining <= 0) {
            return false;
        }
        pollfd pollFd{readFd, POLLIN, 0};
        const int ready = ::poll(&pollFd, 1, static_cast<int>(remaining));
        if (ready < 0) {
            if (errno == EINTR) {
                continue;
            }
            return false;
        }
        if (ready == 0) {
            return false;
        }
        if ((pollFd.revents & (POLLERR | POLLNVAL)) != 0) {
            return false;
        }
        const ssize_t count = ::read(readFd, chunk, sizeof(chunk));
        if (count > 0) {
            if (data.size() + static_cast<size_t>(count) > kMaxPrimarySelectionBytes) {
                return false;
            }
            data.append(chunk, static_cast<size_t>(count));
            continue;
        }
        if (count == 0) {
            break;
        }
        if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) {
            continue;
        }
        return false;
    }
    out = std::move(data);
    return true;
}

bool readOfferData(ext_data_control_offer_v1 *offer, wl_display *display,
                   const char *mime, int timeoutMs, std::string &out) {
    int fds[2];
    if (::pipe2(fds, O_CLOEXEC) != 0) {
        return false;
    }
    const int flags = ::fcntl(fds[0], F_GETFL, 0);
    if (flags >= 0) {
        (void)::fcntl(fds[0], F_SETFL, flags | O_NONBLOCK);
    }
    ext_data_control_offer_v1_receive(offer, mime, fds[1]);
    ::close(fds[1]);
    if (wl_display_flush(display) < 0) {
        ::close(fds[0]);
        return false;
    }
    const bool ok = readPipe(fds[0], timeoutMs, out);
    ::close(fds[0]);
    return ok;
}

}

SelectionSource chooseSelectionSource(
    const PrimarySelectionSnapshot &primary,
    const std::string &surroundingSelectedText) {
    if (primary.status == PrimarySelectionStatus::Text && !primary.text.empty()) {
        return {primary.text, "primary"};
    }
    if (primary.status == PrimarySelectionStatus::NoText) {
        return {std::string(), "no-text-selection"};
    }
    if (!surroundingSelectedText.empty()) {
        return {surroundingSelectedText,
                primary.status == PrimarySelectionStatus::Unsupported
                    ? "surrounding-fallback-unavailable"
                    : "surrounding-fallback"};
    }
    return {std::string(), "none"};
}

PrimarySelectionSnapshot readPrimarySelection() {
    PrimarySelectionSnapshot snapshot;
    const char *displayName = std::getenv("WAYLAND_DISPLAY");
    if (displayName == nullptr || *displayName == '\0') {
        snapshot.detail = "WAYLAND_DISPLAY is not set";
        return snapshot;
    }

    ProbeConnection probe;
    probe.display = wl_display_connect(nullptr);
    if (probe.display == nullptr) {
        snapshot.detail = "wl_display_connect failed";
        return snapshot;
    }
    probe.registry = wl_display_get_registry(probe.display);
    wl_registry_add_listener(probe.registry, &kRegistryListener, &probe);
    if (wl_display_roundtrip(probe.display) < 0) {
        snapshot.detail = "registry roundtrip failed";
        return snapshot;
    }
    if (probe.manager == nullptr) {
        snapshot.detail = "compositor has no ext_data_control_manager_v1";
        return snapshot;
    }
    if (probe.seat == nullptr) {
        snapshot.detail = "compositor has no wl_seat";
        return snapshot;
    }
    probe.device =
        ext_data_control_manager_v1_get_data_device(probe.manager, probe.seat);
    ext_data_control_device_v1_add_listener(probe.device, &kDeviceListener, &probe);
    if (wl_display_roundtrip(probe.display) < 0) {
        snapshot.detail = "data device roundtrip failed";
        return snapshot;
    }
    if (probe.deviceFinished) {
        snapshot.detail = "data device finished";
        return snapshot;
    }
    if (!probe.primaryEventSeen) {
        snapshot.detail = "compositor does not support primary selection";
        return snapshot;
    }
    if (!probe.hasPrimaryOffer || probe.primaryOffer == nullptr) {
        snapshot.status = PrimarySelectionStatus::NoSelection;
        snapshot.detail = "no primary selection";
        return snapshot;
    }

    snapshot.detail = joinMimes(probe.primaryMimes);
    const bool hasUtf8Mime = containsMime(probe.primaryMimes, kUtf8MimeType);
    const bool hasTextMime = containsMime(probe.primaryMimes, kTextMimeType);
    if (containsMime(probe.primaryMimes, kPasswordMimeType)) {
        std::string hint;
        if (readOfferData(probe.primaryOffer, probe.display, kPasswordMimeType,
                          kPasswordHintReadTimeoutMs, hint)) {
            while (!hint.empty() && hint.back() == '\0') {
                hint.pop_back();
            }
            if (hint == "secret") {
                snapshot.status = PrimarySelectionStatus::NoText;
                snapshot.detail = "password manager marked the selection as secret";
                return snapshot;
            }
        }
    }
    if (!hasUtf8Mime && !hasTextMime) {
        snapshot.status = PrimarySelectionStatus::NoText;
        return snapshot;
    }

    std::string data;
    if (!readOfferData(probe.primaryOffer, probe.display,
                       hasUtf8Mime ? kUtf8MimeType : kTextMimeType,
                       kPrimarySelectionReadTimeoutMs, data)) {
        snapshot.status = PrimarySelectionStatus::ReadFailed;
        snapshot.detail += " (read timed out)";
        return snapshot;
    }
    while (!data.empty() && data.back() == '\0') {
        data.pop_back();
    }
    snapshot.status = PrimarySelectionStatus::Text;
    snapshot.text = std::move(data);
    return snapshot;
}

}
