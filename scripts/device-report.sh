#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Collects the evidence of a test on a phone. Runs on the computer that the phone is connected to.
# It only reads: it installs, changes and deletes nothing on the phone.
#
#   scripts/device-report.sh TEST-ID [FOLDER]     for example: scripts/device-report.sh A09-04
set -u
id=${1:?name of the test, for example A09-04}
out=${2:-device-results}/$id-$(date +%Y%m%d-%H%M%S)
app=com.orailnoor.droiddesk
adb get-state >/dev/null || { echo "No phone: connect it and allow USB debugging."; exit 1; }
mkdir -p "$out"
{
    for p in ro.product.manufacturer ro.product.model ro.build.version.release ro.build.version.sdk \
        ro.build.version.security_patch ro.product.cpu.abi ro.board.platform ro.hardware.egl ro.build.type; do
        echo "$p = $(adb shell getprop $p | tr -d '\r')"
    done
    echo "kernel = $(adb shell uname -r | tr -d '\r')"
    echo "page size = $(adb shell getconf PAGE_SIZE 2>/dev/null | tr -d '\r')"
    echo "SELinux = $(adb shell getenforce | tr -d '\r')"
    echo "su = $(adb shell 'command -v su || echo none' | tr -d '\r')"
    adb shell dumpsys package $app | grep -E 'versionName|versionCode|userId=|firstInstallTime|lastUpdateTime'
} >"$out/phone.txt"
# Every process of the app and of Ubuntu, with its rights. All must have the app's user, no
# capability (CapEff 0) and the system call filter (Seccomp 2).
adb shell sh <<'PHONE' >"$out/processes.txt"
u=$(dumpsys package com.orailnoor.droiddesk | grep -m1 -o 'userId=[0-9]*' | cut -d= -f2)
echo "app user $u"
for p in /proc/[0-9]*; do
    s=$(cat $p/status 2>/dev/null) || continue
    [ "$(echo "$s" | grep '^Uid:' | tr -s '\t ' ' ' | cut -d' ' -f2)" = "$u" ] || continue
    echo "${p#/proc/} $(tr '\0\n' '  ' <$p/cmdline | cut -c1-90) | $(echo "$s" | grep -E '^(Uid|CapEff|Seccomp|NoNewPrivs|VmRSS):' | tr -s '\n\t' '  ')"
done
PHONE
adb shell ps -A -o USER,PID,PPID,NAME | grep -iE 'proot|Xorg|droiddesk|xfce|root .*su$' >"$out/ps.txt"
adb logcat -d -v threadtime >"$out/logcat-all.txt"
grep -E 'DroidDesk|LorieNative|gles-renderer|tx11-request' "$out/logcat-all.txt" >"$out/logcat-app.txt"
grep -E "avc: +denied.*$app|SIGSYS|seccomp|Fatal signal|FATAL EXCEPTION|ANR in $app|lowmemorykiller.*$app" \
    "$out/logcat-all.txt" >"$out/problems.txt"
adb shell dumpsys meminfo $app >"$out/memory.txt"
adb exec-out screencap -p >"$out/screen.png"
echo "Saved in $out"
echo "Possible problems: $(wc -l <"$out/problems.txt") lines in problems.txt"
echo "Processes without the filter or with rights: $(grep -cvE 'CapEff: 0+ .*Seccomp: 2|^app user' "$out/processes.txt")"
