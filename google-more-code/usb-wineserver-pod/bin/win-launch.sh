#!/usr/bin/env bash
set -euo pipefail

USB_MOUNT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
POD_NAME="usb-wine-kernel"
IMAGE_NAME="localhost/usb-wine-kernel:latest"
HOST_UID="$(id -u)"
HOST_GID="$(id -g)"

usage() {
  echo "Usage: $0 <start-kernel|stop-kernel|run|shell> [exe_path_or_args...]"
  exit 1
}

[ $# -lt 1 ] && usage
CMD="$1"
shift

ensure_kernel_pod() {
  if ! podman pod exists "${POD_NAME}"; then
    TMP_YAML="$(mktemp /tmp/usb-wine-pod.XXXXXX.yaml)"
    sed -e "s|__USB_MOUNT__|${USB_MOUNT}|g" \
        -e "s|runAsUser: 1000|runAsUser: ${HOST_UID}|g" \
        -e "s|runAsGroup: 1000|runAsGroup: ${HOST_GID}|g" \
        "${USB_MOUNT}/pod/wine-kernel-pod.yaml" > "${TMP_YAML}"

    podman play kube --userns=keep-id "${TMP_YAML}"
    rm -f "${TMP_YAML}"
    sleep 1
  elif [ "$(podman pod inspect --format '{{.State}}' "${POD_NAME}")" != "Running" ]; then
    podman pod start "${POD_NAME}"
    sleep 1
  fi
}

case "${CMD}" in
  start-kernel)
    ensure_kernel_pod
    echo "Wineserver kernel pod '${POD_NAME}' is running."
    ;;

  stop-kernel)
    if podman pod exists "${POD_NAME}"; then
      podman pod stop "${POD_NAME}" || true
      podman pod rm -f "${POD_NAME}" || true
    fi
    rm -rf "${USB_MOUNT}/runtime/"*
    echo "Wineserver kernel pod stopped."
    ;;

  run)
    [ $# -lt 1 ] && usage
    ensure_kernel_pod

    # Compute exact Wine socket symlink path inside the app container
    PREFIX_DEV=$(stat -c '%d' "${USB_MOUNT}/wineprefix")
    PREFIX_INO=$(stat -c '%i' "${USB_MOUNT}/wineprefix")
    HEX_DEV=$(printf '%x' "${PREFIX_DEV}")
    HEX_INO=$(printf '%x' "${PREFIX_INO}")

    # Pass host display (X11/Wayland) and audio (PulseAudio/PipeWire) sockets into the pod
    EXTRA_MOUNTS=()
    EXTRA_ENVS=(
      -e WINEPREFIX=/wineprefix
      -e WINEARCH=win64
      -e WINEDEBUG=-all
    )

    if [ -n "${DISPLAY:-}" ] && [ -d /tmp/.X11-unix ]; then
      EXTRA_MOUNTS+=(-v /tmp/.X11-unix:/tmp/.X11-unix:ro)
      EXTRA_ENVS+=(-e "DISPLAY=${DISPLAY}")
      [ -n "${XAUTHORITY:-}" ] && [ -f "${XAUTHORITY}" ] && \
        EXTRA_MOUNTS+=(-v "${XAUTHORITY}:/tmp/.Xauthority:ro") && \
        EXTRA_ENVS+=(-e XAUTHORITY=/tmp/.Xauthority)
    fi

    if [ -n "${XDG_RUNTIME_DIR:-}" ] && [ -d "${XDG_RUNTIME_DIR}" ]; then
      EXTRA_MOUNTS+=(-v "${XDG_RUNTIME_DIR}:${XDG_RUNTIME_DIR}:ro")
      EXTRA_ENVS+=(-e "XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR}")
      [ -n "${WAYLAND_DISPLAY:-}" ] && EXTRA_ENVS+=(-e "WAYLAND_DISPLAY=${WAYLAND_DISPLAY}")
      [ -S "${XDG_RUNTIME_DIR}/pulse/native" ] && \
        EXTRA_ENVS+=(-e "PULSE_SERVER=unix:${XDG_RUNTIME_DIR}/pulse/native")
    fi

    [ -d /dev/dri ] && EXTRA_MOUNTS+=(--device /dev/dri)
    [ -d /dev/snd ] && EXTRA_MOUNTS+=(--device /dev/snd)

    # Join the existing wineserver kernel pod (shares IPC, PID, UTS, Network namespaces)
    exec podman run --rm -it \
      --pod "${POD_NAME}" \
      --userns=keep-id \
      --entrypoint /bin/bash \
      -v "${USB_MOUNT}/wineprefix:/wineprefix:Z" \
      -v "${USB_MOUNT}/runtime:/usb-runtime:Z" \
      -v "${USB_MOUNT}/apps:/apps:Z" \
      "${EXTRA_MOUNTS[@]}" \
      "${EXTRA_ENVS[@]}" \
      "${IMAGE_NAME}" \
      -c '
        mkdir -p "/tmp/.wine-$(id -u)"
        ln -sfn "/usb-runtime/server-'"${HEX_DEV}-${HEX_INO}"'" "/tmp/.wine-$(id -u)/server-'"${HEX_DEV}-${HEX_INO}"'"
        exec wine "$@"
      ' -- "$@"
    ;;

  shell)
    ensure_kernel_pod
    exec podman exec -it "${POD_NAME}-wineserver-kernel" /bin/bash
    ;;

  *)
    usage
    ;;
esac
