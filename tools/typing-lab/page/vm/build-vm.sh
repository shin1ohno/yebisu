#!/usr/bin/env bash
# Builds the small Linux of the page and saves it as a v86 state that is
# already waiting for a session. Needs root (chroot), node and network.
#   build-vm.sh WORK_DIR V86_BUILD_DIR OUT_STATE
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$1"
v86="$2"
out="$3"

release=v3.25
mirror="https://dl-cdn.alpinelinux.org/alpine/$release"
apk_tools=apk-tools-static-3.0.15-r0.apk
minirootfs=alpine-minirootfs-3.25.1-x86.tar.gz
bios=https://raw.githubusercontent.com/copy/v86/master/bios

mkdir -p "$work"/{dl,keys,apk,cache}
fetch() { [[ -s "$2" ]] || curl -fsSL --retry 3 -o "$2" "$1"; }
fetch "$mirror/main/x86_64/$apk_tools" "$work/dl/$apk_tools"
fetch "$mirror/releases/x86/$minirootfs" "$work/dl/$minirootfs"
fetch "$bios/seabios.bin" "$work/dl/seabios.bin"
fetch "$bios/vgabios.bin" "$work/dl/vgabios.bin"
tar -xzf "$work/dl/$apk_tools" -C "$work/apk" sbin/apk.static 2>/dev/null
tar -xzf "$work/dl/$minirootfs" -C "$work/keys" --strip-components=4 ./etc/apk/keys

# install ROOT PACKAGE...: a fresh x86 Alpine tree with these packages.
install_root() {
  local root="$1"
  shift
  rm -rf "${root:?}"
  mkdir -p "$root"
  "$work/apk/sbin/apk.static" --arch x86 --root "$root" --initdb \
    --keys-dir "$work/keys" --cache-dir "$work/cache" \
    -X "$mirror/main" -X "$mirror/community" --quiet add "$@"
}

if [[ ! -s "$work/vimwait.so" || "$here/agent.c" -nt "$work/agent" || "$here/vimwait.c" -nt "$work/vimwait.so" ]]; then
  install_root "$work/dev" gcc musl-dev
  mkdir -p "$work/dev/tmp"
  cp "$here"/{agent.c,vimwait.c} "$work/dev/tmp/"
  strict=(-O2 -Wall -Wextra -Werror)
  chroot "$work/dev" gcc "${strict[@]}" -static -o /tmp/agent /tmp/agent.c
  chroot "$work/dev" gcc "${strict[@]}" -shared -fPIC -s -o /tmp/vimwait.so /tmp/vimwait.c
  cp "$work/dev/tmp"/{agent,vimwait.so} "$work/"
fi

root="$work/root"
install_root "$root" busybox bash vim less nano ncurses-terminfo-base
# Only the kernel of its package: the drivers this machine needs are built in.
if [[ ! -s "$work/vmlinuz" ]]; then
  "$work/apk/sbin/apk.static" --arch x86 --root "$root" --keys-dir "$work/keys" \
    -X "$mirror/main" fetch --quiet --output "$work/dl" linux-virt
  tar -xzf "$work"/dl/linux-virt-*.apk -C "$work" --strip-components=1 boot/vmlinuz-virt 2>/dev/null
  mv "$work/vmlinuz-virt" "$work/vmlinuz"
fi
"$work/apk/sbin/apk.static" --root "$root" info -v 2>/dev/null | sort > "$work/packages.txt"
basename -s .apk "$work"/dl/linux-virt-*.apk >> "$work/packages.txt"

# Only what the session uses: it all lives in the page's memory.
rm -rf "${root:?}"/{boot,lib/modules,lib/apk,var/cache,etc/apk,media,srv,opt,home}
find "$root/usr/share" -mindepth 1 -maxdepth 1 ! -name vim ! -name terminfo -exec rm -rf {} +
vimdir="$(echo "$root"/usr/share/vim/vim[0-9]*)"
rm -rf "${vimdir:?}"/{doc,tutor,lang,spell,print,macros,compiler,pack,import,keymap,indent,tools,syntax,ftplugin,autoload,colors,plugin}
rm -f "${vimdir:?}"/*.vim "$root/etc/vim/vimrc"
mkdir -p "$root"/{dev,proc,sys,tmp,sbin,home/you,etc/vim}
cp "$work/agent" "$root/sbin/agent"
cp "$work/vimwait.so" "$root/usr/lib/vimwait.so"
install -D -m 755 "$here/vim.sh" "$root/usr/local/bin/vim"
ln -sf vim "$root/usr/local/bin/vi"
install -m 755 "$here/init" "$root/init"
cp "$here/bashrc" "$root/home/you/.bashrc"
cp "$here/vimrc" "$root/home/you/.vimrc"
cp "$here"/home/* "$root/home/you/"
printf 'you:x:0:0:you:/home/you:/bin/bash\n' > "$root/etc/passwd"
printf 'root:x:0:\n' > "$root/etc/group"
(cd "$root" && find . | cpio -o -H newc --quiet) > "$work/root.cpio"
gzip -9 -c "$work/root.cpio" > "$work/root.cpio.gz"
ls -l "$work/root.cpio" "$work/root.cpio.gz"

node "$here/make-state.mjs" "$v86" "$work" "$out"
