#!/bin/sh
# Embedded in DEB maintainer scripts and RPM scriptlets. The two public
# discovery names are never package-owned files of the developer build.
set -eu
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
private=/usr/lib/openless-gpui-dev/resources/linux-fcitx5-plugin
config=/usr/share/fcitx5/addon/openless.conf
case "$format" in
    deb) library=/usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so ;;
    rpm) library=/usr/lib64/fcitx5/libopenless.so ;;
    *) exit 0 ;;
esac

exists() { [ -e "$1" ] || [ -L "$1" ]; }
ours() { [ -L "$1" ] && [ "$(readlink "$1")" = "$private/${1##*/}" ]; }
unlink_ours() {
    for entry in "$config" "$library"; do
        if ours "$entry"; then
            unlink "$entry" || echo "OpenLess GPUI Dev: cannot remove $entry" >&2
        fi
    done
}

case "$action" in
    remove) unlink_ours; exit 0 ;;
    reconcile) ;;
    *) exit 0 ;;
esac

# Include partial installations, other distro layouts and dangling symlinks.
# Never inspect user profiles or contact a running Fcitx session as root.
for entry in /usr/bin/openless /usr/lib/openless/openless-linux-web \
    /usr/share/openless/version /usr/share/applications/openless.desktop \
    /usr/local/bin/openless /usr/local/share/fcitx5/addon/openless.conf \
    /usr/local/lib*/fcitx5/libopenless.so /usr/local/lib/*/fcitx5/libopenless.so \
    /usr/lib*/fcitx5/libopenless.so /usr/lib/*/fcitx5/libopenless.so "$config" "$library"; do
    if [ "$entry" = "$config" ] || [ "$entry" = "$library" ]; then
        if ours "$entry"; then continue; fi
    fi
    if exists "$entry"; then
        unlink_ours
        exit 0
    fi
done

# Publish the config last. ln -T without -f never replaces another provider.
# On a partial failure retract only links targeting the private payload.
if [ ! -f "$private/libopenless.so" ] || [ ! -f "$private/openless.conf" ]; then
    unlink_ours
    exit 0
fi
for entry in "$library" "$config"; do
    if ours "$entry"; then continue; fi
    if ! mkdir -p "${entry%/*}" || ! ln -sT "$private/${entry##*/}" "$entry"; then
        unlink_ours
        echo "OpenLess GPUI Dev: Fcitx addon unavailable, using host fallback" >&2
        exit 0
    fi
done
exit 0
