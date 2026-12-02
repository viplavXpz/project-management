#!/usr/bin/env bash
# Provision a fresh Ubuntu 24.04 LTS VPS for the Xperienz stack (Plan 8 H8). Run as root; safe to
# run again (every step checks first). Nothing here touches the application or its data.
#
#   sudo bash provision.sh --authorized-key-file ~/xp_deploy.pub            # first run
#   sudo bash provision.sh --authorized-key-file ~/xp_deploy.pub --check    # what would change?
#
# Flags:
#   --deploy-user NAME          the unprivileged user that runs deployments (default xp)
#   --authorized-key-file FILE  SSH public key(s) for that user (required: root login and
#                               passwords are turned off, so without a key you would be locked out)
#   --ssh-port N                SSH port (default 22)
#   --swap SIZE                 swap file size (default 4G; 0 = none)
#   --auto-reboot HH:MM         reboot at that time (server time, UTC) after updates that need
#                               it; without this flag the server never reboots by itself
#   --docker-major N            the Docker Engine major version to install and hold (default 28)
#   --check                     print what would change and exit 0 (nothing to do) or 1
#
# Docker publishes container ports straight into the firewall's NAT table, AROUND ufw: a port
# published in docker-compose.yml is open to the internet even if ufw denies it. That is why only
# Caddy publishes ports (scripts/check-compose.ps1 enforces it). See deploy/vps/README.md.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy_user="xp"
key_file=""
ssh_port=22
swap_size="4G"
auto_reboot=""
docker_major=28
CHECK=false

usage() {
	sed -n '2,/^set -euo/p' "$0" | sed -e '/^set -euo/d' -e 's/^# \{0,1\}//'
}

while [[ $# -gt 0 ]]; do
	case "$1" in
	--deploy-user)
		deploy_user="${2:?--deploy-user needs a name}"
		shift 2
		;;
	--authorized-key-file)
		key_file="${2:?--authorized-key-file needs a file}"
		shift 2
		;;
	--ssh-port)
		ssh_port="${2:?--ssh-port needs a number}"
		shift 2
		;;
	--swap)
		swap_size="${2:?--swap needs a size}"
		shift 2
		;;
	--auto-reboot)
		auto_reboot="${2:?--auto-reboot needs HH:MM}"
		shift 2
		;;
	--docker-major)
		docker_major="${2:?--docker-major needs a number}"
		shift 2
		;;
	--check)
		CHECK=true
		shift
		;;
	-h | --help)
		usage
		exit 0
		;;
	*)
		echo "unknown flag: $1" >&2
		usage >&2
		exit 64
		;;
	esac
done

[[ "$deploy_user" =~ ^[a-z][a-z0-9_-]{0,30}$ ]] || { echo "bad --deploy-user" >&2; exit 64; }
if ! [[ "$ssh_port" =~ ^[0-9]+$ ]] || ((ssh_port < 1 || ssh_port > 65535)); then
	echo "bad --ssh-port" >&2
	exit 64
fi
[[ "$swap_size" =~ ^(0|[0-9]+[MG])$ ]] || { echo "bad --swap (for example 4G, 512M or 0)" >&2; exit 64; }
[[ -z "$auto_reboot" || "$auto_reboot" =~ ^([01][0-9]|2[0-3]):[0-5][0-9]$ ]] || { echo "bad --auto-reboot (HH:MM)" >&2; exit 64; }
[[ "$docker_major" =~ ^[0-9]+$ ]] || { echo "bad --docker-major" >&2; exit 64; }
if [[ -z "$key_file" ]]; then
	echo "--authorized-key-file is required (password and root SSH login are turned off)" >&2
	exit 64
fi
[[ -r "$key_file" ]] || { echo "cannot read $key_file" >&2; exit 66; }
grep -Eq '^(ssh-(ed25519|rsa)|ecdsa-sha2-[a-z0-9]+|sk-[a-z0-9@.-]+) ' "$key_file" || {
	echo "$key_file holds no SSH public key" >&2
	exit 66
}
if ! $CHECK && [[ $EUID -ne 0 ]]; then
	echo "run as root (sudo), or use --check" >&2
	exit 77
fi
if [[ -r /etc/os-release ]]; then
	# shellcheck disable=SC1091
	. /etc/os-release
	if [[ "${ID:-}" != "ubuntu" || "${VERSION_ID:-}" != "24.04" ]]; then
		echo "this script is for Ubuntu 24.04 LTS (found ${PRETTY_NAME:-unknown})" >&2
		exit 1
	fi
fi

changes=0
log() { printf '%s\n' "$*"; }

# ensure "<what>" <check function> <apply function>
ensure() {
	local desc="$1" check="$2" apply="$3"
	if "$check"; then
		log "ok:    $desc"
		return 0
	fi
	changes=$((changes + 1))
	if $CHECK; then
		log "would: $desc"
		return 0
	fi
	log "apply: $desc"
	"$apply"
}

# A file holds exactly this content.
file_is() { [[ -f "$1" ]] && [[ "$(cat "$1")" == "$2" ]]; }
write_file() { # path content [mode]
	mkdir -p "$(dirname "$1")"
	printf '%s\n' "$2" >"$1"
	chmod "${3:-0644}" "$1"
}
pkg_installed() { dpkg -s "$1" >/dev/null 2>&1; }
apt_updated=false
# Refresh the package lists; says so and stops when that fails (never a silent exit).
apt_update() {
	if ! DEBIAN_FRONTEND=noninteractive apt-get update -qq; then
		echo "provision: apt-get update failed: the package lists could not be refreshed (network? a bad repository file?)" >&2
		exit 1
	fi
	apt_updated=true
}
apt_install() {
	$apt_updated || apt_update
	DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends "$@"
}

# --- Packages ---------------------------------------------------------------------------------
base_pkgs=(ca-certificates curl gnupg ufw fail2ban chrony unattended-upgrades apt-listchanges)
base_pkgs_ok() {
	local p
	for p in "${base_pkgs[@]}"; do pkg_installed "$p" || return 1; done
}
base_pkgs_apply() { apt_install "${base_pkgs[@]}"; }
ensure "install ${base_pkgs[*]}" base_pkgs_ok base_pkgs_apply

# --- The deploy user and its SSH key ----------------------------------------------------------
user_ok() { id "$deploy_user" >/dev/null 2>&1; }
user_apply() { adduser --disabled-password --gecos "" "$deploy_user"; }
ensure "create user $deploy_user (no password)" user_ok user_apply

home_dir() { getent passwd "$deploy_user" | cut -d: -f6; }
keys_ok() {
	local f line
	user_ok || return 1
	f="$(home_dir)/.ssh/authorized_keys"
	[[ -f "$f" ]] || return 1
	while IFS= read -r line; do
		[[ -z "$line" || "$line" == \#* ]] && continue
		grep -qxF "$line" "$f" || return 1
	done <"$key_file"
}
keys_apply() {
	local h line
	h="$(home_dir)"
	install -d -m 0700 -o "$deploy_user" -g "$deploy_user" "$h/.ssh"
	touch "$h/.ssh/authorized_keys"
	while IFS= read -r line; do
		[[ -z "$line" || "$line" == \#* ]] && continue
		grep -qxF "$line" "$h/.ssh/authorized_keys" || printf '%s\n' "$line" >>"$h/.ssh/authorized_keys"
	done <"$key_file"
	chown "$deploy_user:$deploy_user" "$h/.ssh/authorized_keys"
	chmod 0600 "$h/.ssh/authorized_keys"
}
ensure "install the SSH key(s) of $key_file for $deploy_user" keys_ok keys_apply

# --- SSH: keys only, no root -------------------------------------------------------------------
sshd_conf="PasswordAuthentication no
KbdInteractiveAuthentication no
PermitRootLogin no
PubkeyAuthentication yes
MaxAuthTries 3
X11Forwarding no
AllowUsers $deploy_user"
sshd_file="/etc/ssh/sshd_config.d/10-xperienz.conf"
sshd_ok() { file_is "$sshd_file" "$sshd_conf"; }
sshd_apply() {
	# Never lock the owner out: the key must already be installed for the deploy user.
	keys_ok || { echo "refusing to turn off password login: no key installed for $deploy_user" >&2; exit 1; }
	write_file "$sshd_file" "$sshd_conf"
	sshd -t || { rm -f "$sshd_file"; echo "sshd rejected the configuration; removed it" >&2; exit 1; }
	systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null || true
}
ensure "SSH: keys only, no root login, only $deploy_user" sshd_ok sshd_apply

socket_file="/etc/systemd/system/ssh.socket.d/10-xperienz-port.conf"
socket_conf="[Socket]
ListenStream=
ListenStream=$ssh_port"
socket_ok() {
	if ((ssh_port == 22)); then [[ ! -f "$socket_file" ]]; else file_is "$socket_file" "$socket_conf"; fi
}
socket_apply() {
	if ((ssh_port == 22)); then
		rm -f "$socket_file"
	else
		write_file "$socket_file" "$socket_conf"
		# Allow the new port before sshd moves to it, or the next login fails.
		ufw allow "$ssh_port/tcp" >/dev/null
	fi
	systemctl daemon-reload
	systemctl restart ssh.socket 2>/dev/null || systemctl restart ssh 2>/dev/null || true
}
ensure "SSH listens on port $ssh_port" socket_ok socket_apply

# --- Firewall ---------------------------------------------------------------------------------
ufw_rules=("$ssh_port/tcp" "80/tcp" "443/tcp" "443/udp")
ufw_ok() {
	local out r
	command -v ufw >/dev/null 2>&1 || return 1
	out="$(ufw status verbose 2>/dev/null || true)"
	grep -q '^Status: active' <<<"$out" || return 1
	grep -q 'Default: deny (incoming), allow (outgoing)' <<<"$out" || return 1
	for r in "${ufw_rules[@]}"; do
		grep -Eq "^${r}[[:space:]]+(ALLOW|LIMIT) IN" <<<"$out" || return 1
	done
}
ufw_apply() {
	local r
	ufw default deny incoming >/dev/null
	ufw default allow outgoing >/dev/null
	ufw limit "${ssh_port}/tcp" >/dev/null
	for r in 80/tcp 443/tcp 443/udp; do ufw allow "$r" >/dev/null; done
	ufw --force enable >/dev/null
}
ensure "ufw: deny incoming; allow SSH ($ssh_port), 80/tcp, 443/tcp, 443/udp" ufw_ok ufw_apply

# --- fail2ban, chrony, journald ---------------------------------------------------------------
f2b_conf="[sshd]
enabled = true
port = $ssh_port
backend = systemd
maxretry = 4
findtime = 10m
bantime = 1h"
f2b_file="/etc/fail2ban/jail.d/10-xperienz.local"
f2b_ok() { file_is "$f2b_file" "$f2b_conf" && systemctl is-enabled fail2ban >/dev/null 2>&1; }
f2b_apply() {
	write_file "$f2b_file" "$f2b_conf"
	systemctl enable --now fail2ban >/dev/null
	systemctl restart fail2ban
}
ensure "fail2ban watches sshd" f2b_ok f2b_apply

chrony_ok() { systemctl is-enabled chrony >/dev/null 2>&1; }
chrony_apply() { systemctl enable --now chrony >/dev/null; }
ensure "chrony keeps the clock right" chrony_ok chrony_apply

journal_file="/etc/systemd/journald.conf.d/10-xperienz.conf"
journal_conf="[Journal]
SystemMaxUse=500M"
journal_ok() { file_is "$journal_file" "$journal_conf"; }
journal_apply() {
	write_file "$journal_file" "$journal_conf"
	systemctl restart systemd-journald
}
ensure "journald keeps at most 500M" journal_ok journal_apply

# --- Automatic security updates ---------------------------------------------------------------
uu_file="/etc/apt/apt.conf.d/52xperienz-unattended-upgrades"
uu_ok() { [[ -f "$uu_file" ]] && cmp -s "$here/unattended-upgrades.conf" "$uu_file"; }
uu_apply() { install -m 0644 "$here/unattended-upgrades.conf" "$uu_file"; }
ensure "unattended-upgrades: security updates only" uu_ok uu_apply

auto_file="/etc/apt/apt.conf.d/20auto-upgrades"
auto_conf='APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
APT::Periodic::AutocleanInterval "7";'
auto_ok() { file_is "$auto_file" "$auto_conf"; }
auto_apply() { write_file "$auto_file" "$auto_conf"; }
ensure "apt runs the daily update check" auto_ok auto_apply

reboot_file="/etc/apt/apt.conf.d/53xperienz-reboot"
if [[ -n "$auto_reboot" ]]; then
	reboot_conf="Unattended-Upgrade::Automatic-Reboot \"true\";
Unattended-Upgrade::Automatic-Reboot-WithUsers \"true\";
Unattended-Upgrade::Automatic-Reboot-Time \"$auto_reboot\";"
else
	reboot_conf='Unattended-Upgrade::Automatic-Reboot "false";'
fi
reboot_ok() { file_is "$reboot_file" "$reboot_conf"; }
reboot_apply() { write_file "$reboot_file" "$reboot_conf"; }
ensure "automatic reboot: ${auto_reboot:-off}" reboot_ok reboot_apply

# --- Docker Engine and the compose plugin -----------------------------------------------------
docker_key="/etc/apt/keyrings/docker.asc"
docker_src="/etc/apt/sources.list.d/docker.sources"
docker_src_conf="Types: deb
URIs: https://download.docker.com/linux/ubuntu
Suites: noble
Components: stable
Architectures: $(dpkg --print-architecture 2>/dev/null || echo amd64)
Signed-By: $docker_key"
docker_repo_ok() { [[ -s "$docker_key" ]] && file_is "$docker_src" "$docker_src_conf"; }
docker_repo_apply() {
	install -m 0755 -d /etc/apt/keyrings
	curl -fsSL https://download.docker.com/linux/ubuntu/gpg -o "$docker_key"
	chmod a+r "$docker_key"
	write_file "$docker_src" "$docker_src_conf"
	apt_updated=false
}
ensure "Docker's apt repository" docker_repo_ok docker_repo_apply

docker_pkgs=(docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin)
docker_ok() {
	local v
	pkg_installed docker-ce || return 1
	pkg_installed docker-compose-plugin || return 1
	v="$(dpkg-query -W -f='${Version}' docker-ce 2>/dev/null || true)"
	[[ "$v" == "5:${docker_major}."* ]]
}
docker_apply() {
	local ver madison
	# OPS-1: the lists must be fresh (the repository was only just added), and a failure here
	# must say what failed: with pipefail a bare failing pipeline exited without a word.
	apt_update
	madison="$(apt-cache madison docker-ce)" || { echo "provision: apt-cache madison docker-ce failed" >&2; exit 1; }
	ver="$(printf '%s\n' "$madison" | awk -F'|' '{gsub(/ /,"",$2); print $2}' | grep -E "^5:${docker_major}\." | head -n 1 || true)"
	[[ -n "$ver" ]] || { echo "no docker-ce $docker_major.x in Docker's repository" >&2; exit 1; }
	apt-mark unhold "${docker_pkgs[@]}" >/dev/null 2>&1 || true
	apt_install "docker-ce=$ver" "docker-ce-cli=$ver" containerd.io docker-buildx-plugin docker-compose-plugin
}
ensure "Docker Engine $docker_major.x and the compose plugin" docker_ok docker_apply

hold_ok() { apt-mark showhold 2>/dev/null | grep -qx docker-ce; }
hold_apply() { apt-mark hold "${docker_pkgs[@]}" >/dev/null; }
ensure "hold the Docker packages (upgrade them deliberately)" hold_ok hold_apply

daemon_ok() { [[ -f /etc/docker/daemon.json ]] && cmp -s "$here/daemon.json" /etc/docker/daemon.json; }
daemon_apply() {
	install -d -m 0755 /etc/docker
	install -m 0644 "$here/daemon.json" /etc/docker/daemon.json
	systemctl enable docker >/dev/null
	# live-restore keeps containers running while the daemon restarts.
	systemctl restart docker
}
ensure "Docker daemon.json (log rotation, live-restore)" daemon_ok daemon_apply

group_ok() { id -nG "$deploy_user" 2>/dev/null | tr ' ' '\n' | grep -qx docker; }
group_apply() { usermod -aG docker "$deploy_user"; }
ensure "$deploy_user may run docker (root-equivalent: only deploy keys belong here)" group_ok group_apply

# --- Swap and the application directory -------------------------------------------------------
swap_ok() {
	[[ "$swap_size" == "0" ]] && return 0
	swapon --show=NAME --noheadings 2>/dev/null | grep -q . && return 0
	return 1
}
swap_apply() {
	fallocate -l "$swap_size" /swapfile
	chmod 600 /swapfile
	mkswap /swapfile >/dev/null
	swapon /swapfile
	grep -q '^/swapfile ' /etc/fstab || echo '/swapfile none swap sw 0 0' >>/etc/fstab
	write_file /etc/sysctl.d/90-xperienz.conf "vm.swappiness = 10"
	sysctl -q -p /etc/sysctl.d/90-xperienz.conf
}
ensure "swap ($swap_size)" swap_ok swap_apply

dir_ok() { [[ -d /opt/xperienz && "$(stat -c %U /opt/xperienz)" == "$deploy_user" ]]; }
dir_apply() { install -d -m 0750 -o "$deploy_user" -g "$deploy_user" /opt/xperienz; }
ensure "/opt/xperienz owned by $deploy_user" dir_ok dir_apply

if $CHECK; then
	if ((changes == 0)); then
		log "provision --check: nothing to change"
		exit 0
	fi
	log "provision --check: $changes change(s) needed"
	exit 1
fi
log "provision: done ($changes change(s)). Log in as $deploy_user (ssh -p $ssh_port $deploy_user@<server>) BEFORE closing this session."
