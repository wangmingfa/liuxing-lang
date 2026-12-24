#!/bin/sh
# 真实 OpenSSH 端到端验证：启动仅监听 127.0.0.1 临时端口的 sshd，
# 用包装脚本调用系统 /usr/bin/ssh -F <临时配置>，经 Linc SFTP 客户端执行真实协议操作。
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/../../../.." && pwd)
LX="$REPO_ROOT/target/debug/lx"
if [ ! -x "$LX" ]; then
  echo "missing $LX; build lx first (cargo build -p lx)" >&2
  exit 1
fi

D=$(mktemp -d /tmp/linc_real_ssh.XXXXXX)
PIDFILE="$D/sshd.pid"
cleanup() {
  if [ -f "$PIDFILE" ]; then
    kill "$(cat "$PIDFILE")" 2>/dev/null || true
  fi
  rm -rf "$D"
}
trap cleanup EXIT INT TERM

PORT=$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
)

ssh-keygen -q -t ed25519 -N "" -f "$D/hostkey"
ssh-keygen -q -t ed25519 -N "" -f "$D/client"
cp "$D/client.pub" "$D/authorized_keys"
chmod 600 "$D/hostkey" "$D/authorized_keys" "$D/client"
mkdir "$D/root"
cat > "$D/sshd_config" <<CFG
Port $PORT
ListenAddress 127.0.0.1
HostKey $D/hostkey
PidFile $PIDFILE
AuthorizedKeysFile $D/authorized_keys
StrictModes no
UsePAM no
PasswordAuthentication no
PubkeyAuthentication yes
Subsystem sftp /usr/libexec/sftp-server
LogLevel ERROR
CFG

cat > "$D/ssh_config" <<CFG
Host linc-real-local
  HostName 127.0.0.1
  Port $PORT
  User $(whoami)
  IdentityFile $D/client
  IdentitiesOnly yes
  StrictHostKeyChecking no
  UserKnownHostsFile /dev/null
  BatchMode yes
CFG

cat > "$D/real_ssh" <<WRAP
#!/bin/sh
exec /usr/bin/ssh -F "$D/ssh_config" "\$@"
WRAP
chmod +x "$D/real_ssh"

/usr/sbin/sshd -f "$D/sshd_config" -E "$D/sshd.log"
i=0
while [ "$i" -lt 50 ]; do
  if python3 - "$PORT" <<'PY'
import socket, sys
s = socket.socket()
s.settimeout(0.2)
try:
    s.connect(("127.0.0.1", int(sys.argv[1])))
    sys.exit(0)
except Exception:
    sys.exit(1)
PY
  then
    break
  fi
  i=$((i + 1))
  sleep 0.1
done

"$LX" run "$SCRIPT_DIR/main.lx" -- "$D/real_ssh" "linc-real-local:$D/root"
