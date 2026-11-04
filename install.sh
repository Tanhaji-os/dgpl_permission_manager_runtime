#!/usr/bin/env bash
# ==============================================================================
# 🛡️ DGPL Permission Manager Runtime — Universal Cross-Distro Installer
# ==============================================================================
# Installs dgpl-perm CLI, Slint liquid-glass UI, system tray, and user daemon.
# Compatible with: Arch, Manjaro, Ubuntu, Debian, Fedora, openSUSE, Alpine, etc.
#
# Usage:
#   ./install.sh             # Standard installation (requires sudo for /usr/local/bin)
#   ./install.sh --user      # User-space only (installs to ~/.local/bin, zero sudo)
#   ./install.sh --dry-run   # Preview actions without executing
#   ./install.sh --uninstall # Cleanly remove installed binary and user services
# ==============================================================================

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_NAME="dgpl-perm"
SERVICE_NAME="dgpl-permission-manager.service"
DESKTOP_ENTRY="dgpl-permission-manager.desktop"

# Color Codes
BOLD='\033[1m'
GREEN='\033[0;32m'
BLUE='\033[0;34m'
YELLOW='\033[1;33m'
CYAN='\033[0;36m'
RED='\033[0;31m'
NC='\033[0m'

USER_MODE=false
DRY_RUN=false
UNINSTALL=false

for arg in "$@"; do
    case "$arg" in
        --user)
            USER_MODE=true
            ;;
        --dry-run)
            DRY_RUN=true
            ;;
        --uninstall)
            UNINSTALL=true
            ;;
        -h|--help)
            echo "Usage: ./install.sh [--user] [--dry-run] [--uninstall]"
            exit 0
            ;;
        *)
            echo -e "${RED}Unknown argument: $arg${NC}"
            exit 1
            ;;
    esac
done

if [ "$USER_MODE" = true ]; then
    INSTALL_BIN_DIR="$HOME/.local/bin"
else
    INSTALL_BIN_DIR="/usr/local/bin"
fi

SYSTEMD_USER_DIR="$HOME/.config/systemd/user"
AUTOSTART_DIR="$HOME/.config/autostart"
APPLICATIONS_DIR="$HOME/.local/share/applications"

# ------------------------------------------------------------------------------
# 1. Uninstall Routine
# ------------------------------------------------------------------------------
if [ "$UNINSTALL" = true ]; then
    echo -e "${BOLD}${YELLOW}🗑️ Uninstalling DGPL Permission Manager Runtime...${NC}"
    
    # Stop & disable service if systemd is active
    if command -v systemctl &>/dev/null; then
        echo "Stopping systemd user service..."
        systemctl --user stop "$SERVICE_NAME" 2>/dev/null || true
        systemctl --user disable "$SERVICE_NAME" 2>/dev/null || true
    fi
    
    # Remove files
    rm -f "$SYSTEMD_USER_DIR/$SERVICE_NAME"
    rm -f "$SYSTEMD_USER_DIR/dgpl-permission-manager-tray.service" 2>/dev/null || true
    rm -f "$AUTOSTART_DIR/$DESKTOP_ENTRY"
    rm -f "$APPLICATIONS_DIR/$DESKTOP_ENTRY"
    if [ "$USER_MODE" = false ] && command -v sudo &>/dev/null; then
        sudo rm -f "/usr/local/share/applications/$DESKTOP_ENTRY" 2>/dev/null || true
    fi
    
    if [ "$USER_MODE" = true ]; then
        rm -f "$INSTALL_BIN_DIR/$BIN_NAME"
    else
        if [ -w "$INSTALL_BIN_DIR/$BIN_NAME" ]; then
            rm -f "$INSTALL_BIN_DIR/$BIN_NAME"
        else
            sudo rm -f "$INSTALL_BIN_DIR/$BIN_NAME"
        fi
    fi
    
    if command -v systemctl &>/dev/null; then
        systemctl --user daemon-reload || true
    fi
    
    echo -e "${BOLD}${GREEN}✅ DGPL Permission Manager successfully uninstalled.${NC}"
    exit 0
fi

echo -e "${BOLD}${CYAN}===================================================================${NC}"
echo -e "${BOLD}${CYAN}🛡️ DGPL PERMISSION MANAGER RUNTIME — UNIVERSAL INSTALLER${NC}"
echo -e "${BOLD}${CYAN}===================================================================${NC}"
echo -e "Target Binary Directory : ${BOLD}${GREEN}$INSTALL_BIN_DIR${NC}"
echo -e "User Mode (Zero Sudo)   : ${BOLD}$USER_MODE${NC}"
echo -e "Dry Run Mode            : ${BOLD}$DRY_RUN${NC}\n"

# ------------------------------------------------------------------------------
# 2. Dependency Resolution Across Linux Distributions
# ------------------------------------------------------------------------------
install_system_dependencies() {
    if [ "$DRY_RUN" = true ]; then
        echo -e "${CYAN}[DRY-RUN] Checking & installing distro build dependencies...${NC}"
        return
    fi

    echo -e "${BOLD}📦 Checking system build headers...${NC}"
    if command -v pacman &>/dev/null; then
        echo "Detected Arch / Manjaro Linux."
        sudo pacman -S --needed --noconfirm base-devel fontconfig libxkbcommon wayland pkgconf pipewire || true
    elif command -v apt-get &>/dev/null; then
        echo "Detected Debian / Ubuntu / Mint."
        sudo apt-get update && sudo apt-get install -y build-essential pkg-config libfontconfig1-dev libxkbcommon-dev libwayland-dev libpipewire-0.3-dev || true
    elif command -v dnf &>/dev/null; then
        echo "Detected Fedora / RHEL."
        sudo dnf install -y gcc gcc-c++ fontconfig-devel libxkbcommon-devel wayland-devel pipewire-devel pkgconf-pkg-config || true
    elif command -v zypper &>/dev/null; then
        echo "Detected openSUSE."
        sudo zypper install -y gcc gcc-c++ fontconfig-devel libxkbcommon-devel wayland-devel pipewire-devel pkg-config || true
    elif command -v apk &>/dev/null; then
        echo "Detected Alpine Linux."
        sudo apk add build-base fontconfig-dev libxkbcommon-dev wayland-dev pipewire-dev pkgconf || true
    else
        echo -e "${YELLOW}⚠️ Unknown package manager. Ensure fontconfig, wayland, and pipewire dev headers are installed.${NC}"
    fi
}

# Check for Cargo / Rust
if ! command -v cargo &>/dev/null; then
    echo -e "${RED}❌ Rust toolchain ('cargo') is not installed.${NC}"
    echo -e "Please install Rust via: ${BOLD}curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh${NC}"
    exit 1
fi

if [ "$USER_MODE" = false ]; then
    install_system_dependencies
fi

# ------------------------------------------------------------------------------
# 3. Compilation
# ------------------------------------------------------------------------------
echo -e "\n${BOLD}🔨 Compiling release binary (cargo build --release)...${NC}"
if [ "$DRY_RUN" = false ]; then
    (cd "$SCRIPT_DIR" && cargo build --release)
else
    echo -e "${CYAN}[DRY-RUN] cargo build --release in $SCRIPT_DIR${NC}"
fi

# Locate compiled binary (supports standalone or parent workspace target)
RELEASE_BIN="$SCRIPT_DIR/target/release/$BIN_NAME"
if [ ! -f "$RELEASE_BIN" ] && [ -f "$SCRIPT_DIR/../target/release/$BIN_NAME" ]; then
    RELEASE_BIN="$SCRIPT_DIR/../target/release/$BIN_NAME"
fi

if [ "$DRY_RUN" = false ] && [ ! -f "$RELEASE_BIN" ]; then
    echo -e "${RED}❌ Build finished but binary not found at $RELEASE_BIN${NC}"
    exit 1
fi

# ------------------------------------------------------------------------------
# 4. Binary Installation
# ------------------------------------------------------------------------------
echo -e "\n${BOLD}🚚 Installing $BIN_NAME to $INSTALL_BIN_DIR...${NC}"
if [ "$DRY_RUN" = false ]; then
    mkdir -p "$INSTALL_BIN_DIR"
    if [ "$USER_MODE" = true ]; then
        install -m 755 "$RELEASE_BIN" "$INSTALL_BIN_DIR/$BIN_NAME"
    else
        if [ -w "$INSTALL_BIN_DIR" ]; then
            install -m 755 "$RELEASE_BIN" "$INSTALL_BIN_DIR/$BIN_NAME"
        else
            echo "Requesting sudo privileges to install to $INSTALL_BIN_DIR..."
            sudo install -m 755 "$RELEASE_BIN" "$INSTALL_BIN_DIR/$BIN_NAME"
        fi
    fi
else
    echo -e "${CYAN}[DRY-RUN] install -m 755 $RELEASE_BIN $INSTALL_BIN_DIR/$BIN_NAME${NC}"
fi

# ------------------------------------------------------------------------------
# 4.5 Hardware Privacy Sensor Probe
# ------------------------------------------------------------------------------
echo -e "\n${BOLD}🔍 Probing system privacy sensor hardware...${NC}"
if [ "$DRY_RUN" = false ]; then
    "$INSTALL_BIN_DIR/$BIN_NAME" probe || true
else
    echo -e "${CYAN}[DRY-RUN] $INSTALL_BIN_DIR/$BIN_NAME probe${NC}"
fi

# ------------------------------------------------------------------------------
# 5. Service & Autostart Deployment
# ------------------------------------------------------------------------------
echo -e "\n${BOLD}⚙️ Deploying user services, desktop launcher & autostart...${NC}"
if [ "$DRY_RUN" = false ]; then
    mkdir -p "$SYSTEMD_USER_DIR" "$AUTOSTART_DIR" "$APPLICATIONS_DIR"
    rm -f "$SYSTEMD_USER_DIR/dgpl-permission-manager-tray.service" 2>/dev/null || true
    
    # 5.1 Systemd User Unit (Daemon with embedded resilient background tray supervisor)
    cat <<EOF > "$SYSTEMD_USER_DIR/$SERVICE_NAME"
[Unit]
Description=DGPL Permission Manager Runtime & Privacy Daemon
Documentation=https://github.com/vk-alto-none/dgpl_permission_manager_runtime
After=graphical-session.target pipewire.service
Wants=pipewire.service
PartOf=graphical-session.target

[Service]
Type=simple
ExecStart=$INSTALL_BIN_DIR/$BIN_NAME daemon
Restart=always
RestartSec=3
Environment=PATH=$INSTALL_BIN_DIR:/usr/bin:/bin

[Install]
WantedBy=graphical-session.target default.target
EOF

    # 5.2 Application Menu Launcher (Launches Visual Slint Management GUI directly)
    cat <<EOF > "$APPLICATIONS_DIR/$DESKTOP_ENTRY"
[Desktop Entry]
Type=Application
Name=DGPL Permission Manager
Comment=Android-style Privacy and Runtime Permission Control Center
Exec=$INSTALL_BIN_DIR/$BIN_NAME manage
Icon=security-high
Terminal=false
Categories=Utility;Security;System;Settings;
Keywords=privacy;permission;camera;mic;microphone;sensor;security;
StartupNotify=true
EOF
    if [ "$USER_MODE" = false ] && command -v sudo &>/dev/null; then
        sudo mkdir -p /usr/local/share/applications 2>/dev/null || true
        sudo cp "$APPLICATIONS_DIR/$DESKTOP_ENTRY" /usr/local/share/applications/ 2>/dev/null || true
    fi

    # 5.3 XDG Desktop Autostart Entry (Fallback for non-systemd or desktop environments)
    cat <<EOF > "$AUTOSTART_DIR/$DESKTOP_ENTRY"
[Desktop Entry]
Type=Application
Name=DGPL Permission Manager Daemon
Comment=Android-style Privacy and Runtime Permission Daemon
Exec=$INSTALL_BIN_DIR/$BIN_NAME daemon
Icon=security-high
Terminal=false
Categories=Utility;Security;System;
X-GNOME-Autostart-enabled=true
X-KDE-autostart-after=panel
EOF

    # 5.4 Reload systemd if available and restart service
    if command -v systemctl &>/dev/null; then
        echo "Enabling and restarting systemd user service..."
        systemctl --user daemon-reload
        systemctl --user enable "$SERVICE_NAME" 2>/dev/null || true
        systemctl --user restart "$SERVICE_NAME" 2>/dev/null || true
    fi
else
    echo -e "${CYAN}[DRY-RUN] Generated $SYSTEMD_USER_DIR/$SERVICE_NAME${NC}"
    echo -e "${CYAN}[DRY-RUN] Generated $APPLICATIONS_DIR/$DESKTOP_ENTRY${NC}"
    echo -e "${CYAN}[DRY-RUN] Generated $AUTOSTART_DIR/$DESKTOP_ENTRY${NC}"
fi

echo -e "\n${BOLD}${GREEN}===================================================================${NC}"
echo -e "${BOLD}${GREEN}🎉 DGPL PERMISSION MANAGER RUNTIME SUCCESSFULLY INSTALLED!${NC}"
echo -e "${BOLD}${GREEN}===================================================================${NC}"
echo -e "Binary Path          : ${CYAN}$INSTALL_BIN_DIR/$BIN_NAME${NC}"
echo -e "Open Control Center  : ${CYAN}$BIN_NAME manage${NC} or ${CYAN}$BIN_NAME gui${NC}"
echo -e "Check Live Status    : ${CYAN}$BIN_NAME status${NC}"
echo -e "List Registered Apps : ${CYAN}$BIN_NAME apps${NC}"
echo -e "View System Logs     : ${CYAN}journalctl --user -u $SERVICE_NAME -f${NC}"
echo -e "Uninstall Command    : ${CYAN}./install.sh --uninstall${NC}\n"

