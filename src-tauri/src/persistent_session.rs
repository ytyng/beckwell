// チャットタブの永続セッション (ssh の接続先の Claude だけ)。
// エージェントを接続先の側で ssh のセッションから切り離して起動し、入出力を接続先のファイルに残す。
// 回線が切れてもエージェントは動き続け、接続し直すと、それまでの出力を再生してから続きを中継する。
//
//   ~/.beckwell/sessions/<ID>/
//     in         FIFO。エージェントが読み書き両用 (<>) で開くので、書き手がいなくなっても EOF にならない
//     out.jsonl  エージェントの stdout を全て追記
//     in.jsonl   送った行の写し。再生した権限確認のうち、答えたものを見分けるのに使う
//     pid / cwd / err / attach
//
// JSON の中身は解釈しない。再生の区切りなどは、フロントが読める JSON 行 (`beckwell_*`) で知らせる
use crate::target::{Connection, Target};
use serde::Deserialize;
use std::time::Duration;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);
// 終了は、ロックを待つのに最長 60 秒、未使用かを確かめるのに 5 秒、claude の終了を待つのに 5 秒かかり得る
const STOP_TIMEOUT: Duration = Duration::from_secs(80);
// 一覧に出す、最初のメッセージの行の長さの上限 (長文の貼り付けで一覧の出力を膨らませない)
const TITLE_LINE_LENGTH: usize = 4000;

// 接続先の側の共通部分。
// alive は、記録した起動時刻とも照合する。PID が再利用されて別のプロセス (別の claude を含む) を
// 指している時に、それを動いているセッションと取り違えて止めないように。起動時刻は、/proc がある環境では
// /proc/<pid>/stat の starttime (起動からの tick。時計を合わせても変わらない)、無い環境 (macOS) では ps の lstart を
// ロケールとタイムゾーンを固定して使う (ssh は手元の LANG を送るので、繋ぐ Mac によって形が変わる)。
// ps も /proc も無い環境では kill -0 だけで判断する。
// detach は前の中継の出力 (attach に記録した sh の子の tail) を止め、attach を消す。tail は、親がその sh で、
// 起動時刻も記録と同じ時だけ止める (中継が終わった後に PID が再利用されていても、無関係のプロセスを止めない)。入力の転送は止めない。
// 長い行を FIFO に書いている途中で止めると、断片が残って次の行と繋がるため。転送は 1 行ごとに attach を見て、
// 自分の中継のものでなくなっていれば、書く前に終わる。中継の sh も同じく自分で終わる (それで前の接続の ssh が閉じる)。
// relaying は、attach に記録した中継の sh がこのセッションの中継として生きているかを見る。
// kid は、この sh の子であることを確かめる (自分の子を止める時も、終わった後に PID が再利用されていれば止めない)。
// lock はセッションごとの排他 (起動・引き継ぎ・終了)。lock は symlink で、リンク先が握った sh の「PID:起動時刻」
// (作るのと同時に持ち主が決まるので、持ち主の分からない瞬間が無い)。
// 奪うのは、握った sh が終わっている (起動時刻が合わない場合を含む) 時だけ。生きていても 15 秒取れず、
// それがこのセッションの中継なら止めてから奪う (回線が黙って切れた接続への再生の書き込みで、詰まったままに
// なっていることがある)。終了を握っている sh や、中継と確かめられない sh は止めずに待つ。
// 奪う処理は steal で直列にし、その中で持ち主が確かめたものと同じ時だけ消す (複数の待ち手が同じ終わった持ち主を
// 見た時に、先に奪って握り直した方のロックを、後の方が消さないように)。60 秒待っても取れなければ 2 を返す
const COMMON: &str = r#"umask 077
root="$HOME/.beckwell/sessions"
started() {
  if [ -r "/proc/$1/stat" ]; then
    sed 's/.*) //' "/proc/$1/stat" | cut -d ' ' -f 20
  else
    # 前後の空白を落とす (ps は桁を揃える空白を付ける。attach から read で読み戻すと落ちるので、比べると合わなくなる)
    LC_ALL=C TZ=UTC ps -p "$1" -o lstart= 2>/dev/null | sed 's/^ *//; s/ *$//'
  fi
}
alive() {
  ap=$(cat "$1/pid" 2>/dev/null)
  [ -n "$ap" ] && kill -0 "$ap" 2>/dev/null || return 1
  [ -r "/proc/$ap/stat" ] || command -v ps >/dev/null 2>&1 || return 0
  [ "$(started "$ap")" = "$(cat "$1/started" 2>/dev/null)" ]
}
kid() {
  command -v ps >/dev/null 2>&1 || return 0
  [ "$(ps -p "$1" -o ppid= 2>/dev/null | tr -d ' ')" = "$$" ]
}
detach() {
  [ -f "$1/attach" ] || return 0
  read -r os _ ot ost < "$1/attach"
  [ -n "$ot" ] && [ "$(ps -p "$ot" -o ppid= 2>/dev/null | tr -d ' ')" = "$os" ] &&
    [ "$(started "$ot")" = "$ost" ] && kill "$ot" 2>/dev/null
  rm -f "$1/attach"
}
owner() { [ "$(cut -d ' ' -f 1 "$1/attach" 2>/dev/null)" = "$2" ]; }
relaying() {
  rs=$(cut -d ' ' -f 1 "$1/attach" 2>/dev/null)
  [ -n "$rs" ] && kill -0 "$rs" 2>/dev/null || return 1
  command -v ps >/dev/null 2>&1 || return 0
  ps -ww -p "$rs" -o args= 2>/dev/null | grep -Eq -- "beckwell-session (new|attach) $2( |\$)"
}
me_id="$$:$(started $$)"
owned() {
  kill -0 "${1%%:*}" 2>/dev/null || return 1
  [ -r "/proc/${1%%:*}/stat" ] || command -v ps >/dev/null 2>&1 || return 0
  [ "$(started "${1%%:*}")" = "${1#*:}" ]
}
lock() {
  li=0
  lw=0
  plo=
  until ln -s "$me_id" "$1/lock" 2>/dev/null; do
    [ -d "$1" ] || return 1
    lo=$(readlink "$1/lock" 2>/dev/null)
    if [ -n "$lo" ]; then
      [ "$lo" = "$plo" ] || { plo=$lo; lw=0; }
      lw=$((lw + 1))
      if ! owned "$lo"; then
        if mkdir "$1/steal" 2>/dev/null; then
          [ "$(readlink "$1/lock" 2>/dev/null)" = "$lo" ] && rm -f "$1/lock"
          rmdir "$1/steal"
        fi
      elif [ $lw -ge 75 ] && ps -ww -p "${lo%%:*}" -o args= 2>/dev/null | grep -Eq -- "beckwell-session (new|attach) $2( |\$)"; then
        kill "${lo%%:*}" 2>/dev/null
      fi
    fi
    li=$((li + 1))
    [ $li -ge 300 ] && return 2
    sleep 0.2
  done
}
unlock() { [ "$(readlink "$1/lock" 2>/dev/null)" = "$me_id" ] && rm -f "$1/lock"; }
# wlock は 1 行の書き込みの排他。lock と同じく symlink で、リンク先が握った転送の「PID:起動時刻」。
# 握った転送が終わっていれば (書いている途中で止められた時) 外す。外すのは wsteal で直列にする (lock の steal と同じ理由)。
# 外れている (外した) 時に真、生きている転送が握っている時に偽
wfree() {
  wo=$(readlink "$1/wlock" 2>/dev/null) || return 0
  owned "$wo" && return 1
  if mkdir "$1/wsteal" 2>/dev/null; then
    [ "$(readlink "$1/wlock" 2>/dev/null)" = "$wo" ] && rm -f "$1/wlock"
    rmdir "$1/wsteal"
  fi
  return 0
}
"#;

// $1 = new | attach、$2 = セッションの ID、new の時は残りがエージェントの argv。
// 切断を検知して残りのプロセスを片付けるため、中継 (入力の転送と tail) は子プロセスにして 1 秒ごとに見張る。
// 後から接続した方が勝つ (前の接続の中継を止める)。回線が黙って切れた時、相手の sshd が気づくまで
// 前の接続が残るので、先着にすると繋ぎ直せない。起動から、前の中継の後始末・再生を経て自分を attach に記録するまでは
// lock を握る (同時に繋いだ 2 つが両方とも中継を残さないように。起動の途中を終了に見せないように)
const SESSION_SCRIPT: &str = r#"mode=$1
id=$2
d="$root/$id"
case "$mode" in
new)
  # ディレクトリを作った直後に lock を握る。終了が先に lock を取ってディレクトリを消した時は、claude を起動せずに終わる
  mkdir -p "$root" && mkdir "$d" && ln -s "$me_id" "$d/lock" && mkfifo "$d/in" ||
    { echo "beckwell: could not create $d" >&2; exit 1; }
  pwd -P > "$d/cwd"
  : >> "$d/out.jsonl"; : >> "$d/in.jsonl"
  shift 2
  # setsid が無い環境 (macOS) は nohup だけにする。パイプの ssh のセッションには SIGHUP が届かない
  if command -v setsid >/dev/null 2>&1; then
    setsid nohup "$@" <>"$d/in" >>"$d/out.jsonl" 2>>"$d/err" &
  else
    nohup "$@" <>"$d/in" >>"$d/out.jsonl" 2>>"$d/err" &
  fi
  # 一覧は pid の有無で対象を決めるので、起動時刻を置いてから pid を置く (書きかけを読ませない)。
  # 書けなければ (容量不足など) 起動した claude を止めて終わる (記録の無い claude は、一覧にも出ず止められない)
  cp=$!
  if ! { started "$cp" > "$d/started.tmp" && mv "$d/started.tmp" "$d/started" &&
    echo "$cp" > "$d/pid.tmp" && mv "$d/pid.tmp" "$d/pid"; }; then
    kill "$cp" 2>/dev/null
    rm -rf "$d"
    echo "beckwell: could not record the agent in $d" >&2
    exit 1
  fi
  ;;
attach)
  if ! alive "$d"; then
    echo "beckwell: the persistent session $id is not running" >&2
    exit 3
  fi
  lock "$d" "$id"
  case $? in
  1) echo "beckwell: the persistent session $id is not running" >&2; exit 3 ;;
  2) echo "beckwell: the persistent session $id is busy. Try again" >&2; exit 5 ;;
  esac
  ;;
*) exit 2 ;;
esac
# 起動したばかりのエージェントがすぐ終わった時は、下の見張りが err を出して終わりを知らせる
p=$(cat "$d/pid" 2>/dev/null)
detach "$d"
# 前の転送が書いている途中の行を in.jsonl に写し終えるまで待つ (写す前に読むと、渡し済みの行を beckwell_sent で出せない)。
# 前の転送は wlock を握ってから持ち主を確かめ直すので、attach を消した後に書き始めることはない。
# 生きている転送が 10 秒放さなければ、繋がずに終わる (live にすると、新しい転送が wlock を待ち続けて何も届かない)
i=0
until wfree "$d"; do
  i=$((i + 1))
  if [ $i -ge 50 ]; then
    unlock "$d"
    echo "beckwell: the persistent session $id is busy. Try again" >&2
    exit 5
  fi
  sleep 0.2
done
awk '/^\{"type": *"(control_response|user)"/ { print "{\"type\":\"beckwell_sent\",\"payload\":" $0 "}" }' "$d/in.jsonl"
f="$d/out.jsonl"
n=$(wc -c < "$f")
n=$((n))
# 書きかけの最後の行は再生せず、tail に回す
if [ "$n" -gt 0 ] && [ -n "$(head -c "$n" "$f" | tail -c 1 | tr -d '\n')" ]; then
  n=$((n - $(head -c "$n" "$f" | tail -n 1 | wc -c)))
fi
# 完成したメッセージ (assistant) より前の stream_event (部分メッセージの差分) は落とす。
# result の行は type が先頭に来ないが、必ず assistant の後に来るので assistant だけを見ればよい
head -c "$n" "$f" | awk '
  /^\{"type":"assistant"/ { for (i = 0; i < k; i++) if (b[i] !~ /^\{"type":"stream_event"/) print b[i]; k = 0; print; next }
  { b[k++] = $0 }
  END { for (i = 0; i < k; i++) print b[i] }'
echo '{"type":"beckwell_live"}'
# 転送を始める前に、自分を持ち主として記録する (アプリは繋いだ直後に initialize を送るので、
# 転送が最初の行を読む時点で持ち主が決まっていないと、引き継がれたと見て終わってしまう)
me=$$
echo "$me" > "$d/attach.$me" && mv "$d/attach.$me" "$d/attach"
# 入力は改行まで揃った行だけを渡す。送っている途中で切れた行の断片を FIFO に残すと、次の接続の最初の行と繋がって壊れる。
# 写しは渡した後に残す (先に残すと、渡す前に切れた応答を答え済みとして再生してしまう)。
# 1 行の書き込みは wlock で直列にし、握ってから持ち主を確かめ直す (引き継ぎの瞬間に、前の接続の転送の書きかけと混ざらないように)。
# attach は別名に書いてから mv で置く (書き直しの途中の空のファイルを、転送が持ち主の照合で読まないように)
exec 6<&0
(
  exec 7> "$d/in" > /dev/null 2>&1
  # この転送 (サブシェル) の PID。$$ は親の sh のもの
  fp=$(exec sh -c 'echo "$PPID"')
  fid="$fp:$(started "$fp")"
  while IFS= read -r line <&6; do
    owner "$d" "$me" || break
    until ln -s "$fid" "$d/wlock" 2>/dev/null; do [ -d "$d" ] || exit 0; wfree "$d"; sleep 0.05; done
    if owner "$d" "$me"; then
      printf '%s\n' "$line" >&7
      printf '%s\n' "$line" >> "$d/in.jsonl"
    fi
    rm -f "$d/wlock"
  done
) &
e=$!
exec 6<&-
tail -c +"$((n + 1))" -f "$f" &
t=$!
echo "$me $e $t $(started "$t")" > "$d/attach.$me" && mv "$d/attach.$me" "$d/attach"
unlock "$d"
# claude の終わりは起動時刻まで照合して見る。転送の終わりも、自分の子であることまで見る
# (終わった後に PID が別のプロセスに使われると、kill -0 では終わりに気づかない)
while kill -0 "$e" 2>/dev/null && kid "$e" && owner "$d" "$me"; do
  if ! alive "$d"; then
    # tail が最後の出力を流し切るのを待つ
    sleep 2
    for c in "$t" "$e"; do kid "$c" && kill "$c" 2>/dev/null; done
    tail -n 20 "$d/err" >&2
    echo '{"type":"beckwell_session_ended"}'
    rm -rf "$d"
    exit 0
  fi
  sleep 1
done
# attach は消さない。持ち主を確かめてから消すまでの間に、新しい接続の attach に替わっていると、それを消してしまう。
# 残った attach は、次に繋いだ時の detach が片付ける (その時 tail の親を確かめるので、PID が再利用されていても止めない)
kid "$t" && kill "$t" 2>/dev/null
# 別のタブの End / ✕ で終わらせられた時は、終了のスクリプトが attach を消すので、上のループは持ち主でなくなったと見て抜ける。
# claude が終わっていれば、引き継がれたのではないので、繋いでいるタブに終わりを知らせる (知らせないと Reconnect が出る)
alive "$d" || echo '{"type":"beckwell_session_ended"}'
exit 0
"#;

// 終了したセッションのディレクトリは片付けてから、残りを「@@persistent <ID> <更新時刻 (秒)>」「@@cwd <ディレクトリ>」と、
// 最初のメッセージの行 (あれば) で出す。最後に出力した時刻の新しい順。
// 起動時刻が合わないのに PID が生きている時は、消さずに一覧から外すだけにする。照合を誤った時に、
// 動いている claude のディレクトリを消すと、一覧にも出ず止める手段も無い claude が残るため。
// pid がまだ無いディレクトリは起動の途中なので触らない。中継が繋いでいるもの (lock を握って再生している途中を含む) も、
// その中継が片付けるので触らない
// (中継は claude の終わりに気づいてから、最後の出力を流し切るまで待つ。その間に消すと最後の応答が届かない)
const LIST_SCRIPT: &str = r#"cd "$root" 2>/dev/null || exit 0
for s in *; do
  [ -f "$s/pid" ] || continue
  alive "$s" && continue
  kill -0 "$ap" 2>/dev/null && continue
  relaying "$s" "$s" && continue
  # 繋いでいる途中 (再生の間は attach がまだ無い) か、終了の途中
  lo=$(readlink "$s/lock" 2>/dev/null) && owned "$lo" && continue
  detach "$s"
  rm -rf "$s"
done
# 新しい順は out.jsonl の更新時刻で決める (ディレクトリの更新時刻は、claude が書き足しても変わらない)
ls -t -- */out.jsonl 2>/dev/null | while IFS= read -r o; do
  s=${o%/out.jsonl}
  [ -f "$s/pid" ] || continue
  alive "$s" || continue
  echo "@@persistent $s $(date -r "$s/out.jsonl" +%s 2>/dev/null)"
  echo "@@cwd $(cat "$s/cwd" 2>/dev/null)"
  awk -v max=MAX 'length($0) <= max && /^\{"type":"user"/ && /"content":"/ { print; exit }' "$s/out.jsonl"
done
"#;

// SIGTERM で終わらなければ SIGKILL。中継中の接続も止めてからディレクトリを消す。止めたら stopped、止めなければ kept を出す。
// 起動・引き継ぎと同じ lock の中で行う (起動の途中を終わったものと取り違えない。調べてから止めるまでの間に、
// 別のタブが繋いで送ることもない)。
// $2 が unused の時は、まだ誰も使っていないセッションだけを止める (タブを閉じた時などの自動の後始末)。
// 誰かが繋いでいる (attach に記録した中継の sh が、このセッションの中継として生きている) か、利用者のメッセージが送られていれば止めない。
// 閉じたばかりのタブの中継は 1 秒ほどで終わるので、5 秒までは待つ。
// 起動時刻が合わないのに PID が生きている時は、止めずに失敗を返す (取り違えたプロセスを止めず、記録も消さない)
const STOP_SCRIPT: &str = r#"d="$root/$1"
[ -d "$d" ] || { echo stopped; exit 0; }
lock "$d" "$1"
case $? in
1) echo stopped; exit 0 ;;
2) echo "beckwell: the persistent session $1 is busy. Try again" >&2; exit 5 ;;
esac
if [ "$2" = unused ]; then
  i=0
  while relaying "$d" "$1"; do
    i=$((i + 1))
    [ $i -ge 25 ] && { unlock "$d"; echo kept; exit 0; }
    sleep 0.2
  done
  if grep -Eq '^\{"type": *"user"' "$d/in.jsonl" 2>/dev/null; then
    unlock "$d"
    echo kept
    exit 0
  fi
fi
if ! alive "$d" && kill -0 "$ap" 2>/dev/null; then
  unlock "$d"
  echo "beckwell: could not confirm that process $ap is the agent of $1" >&2
  exit 4
fi
if alive "$d"; then
  kill "$ap"
  i=0
  while alive "$d" && [ $i -lt 10 ]; do sleep 0.5; i=$((i + 1)); done
  # 終わった後に PID が再利用されていれば、alive が偽になるので送らない
  alive "$d" && kill -9 "$ap"
fi
detach "$d"
rm -rf "$d"
echo stopped
"#;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistentRequest {
    // フロントが作る ID (UUID)。接続先のディレクトリ名になる
    pub id: String,
    // true なら動いているセッションに繋ぐ。false なら新しく起動して繋ぐ
    pub attach: bool,
}

pub fn check_target(target: &Target) -> Result<(), String> {
    match target.connection {
        Connection::Ssh(_) => Ok(()),
        _ => Err("Persistent sessions are only available on ssh targets".to_string()),
    }
}

fn script(body: &str) -> String {
    format!("{}{}", COMMON, body)
}

// 接続先で実行する argv。agent_argv はエージェントの起動コマンド (attach の時は使わない)
pub fn session_argv(request: &PersistentRequest, agent_argv: Vec<String>) -> Result<Vec<String>, String> {
    crate::claude_sessions::check_session_id(&request.id)?;
    let mut argv = vec![
        "sh".to_string(),
        "-c".to_string(),
        script(SESSION_SCRIPT),
        "beckwell-session".to_string(),
        if request.attach { "attach" } else { "new" }.to_string(),
        request.id.clone(),
    ];
    if !request.attach {
        argv.extend(agent_argv);
    }
    Ok(argv)
}

fn run_script(target: &Target, body: &str, args: &[&str], what: &str) -> Result<String, String> {
    run_script_within(target, body, args, what, COMMAND_TIMEOUT)
}

fn run_script_within(target: &Target, body: &str, args: &[&str], what: &str, timeout: Duration) -> Result<String, String> {
    let mut argv = vec!["sh".to_string(), "-c".to_string(), script(body), "beckwell-session".to_string()];
    argv.extend(args.iter().map(|a| a.to_string()));
    let command = crate::target::pipe_command(target, None, &argv);
    crate::claude_sessions::run_with(command, None, timeout, what).map(|out| String::from_utf8_lossy(&out).into_owned())
}

// 接続先で動いている永続セッションの一覧 (LIST_SCRIPT の出力をそのまま返す。解釈はフロント)
#[tauri::command]
pub async fn persistent_sessions(target: Option<String>) -> Result<String, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    check_target(&target)?;
    let body = LIST_SCRIPT.replace("MAX", &TITLE_LINE_LENGTH.to_string());
    // ssh の終了を待つ間、async のランタイムのスレッドを塞がない (claude_sessions と同じ)
    tauri::async_runtime::spawn_blocking(move || run_script(&target, &body, &[], "list the persistent sessions"))
        .await
        .map_err(|e| e.to_string())?
}

// 永続セッションのエージェントを終了させ、記録のディレクトリを消す (Claude Code 自身のセッションの記録は残る)
// only_unused は、まだ誰も使っていない時だけ止める (タブを閉じた時などの自動の後始末)。
// 止めたら true。only_unused で、使われていたので残した時は false
#[tauri::command]
pub async fn persistent_session_stop(target: Option<String>, id: String, only_unused: Option<bool>) -> Result<bool, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    check_target(&target)?;
    crate::claude_sessions::check_session_id(&id)?;
    let mode = if only_unused.unwrap_or(false) { "unused" } else { "all" };
    // 最長 80 秒待つので、async のランタイムのスレッドを塞がない
    let output = tauri::async_runtime::spawn_blocking(move || {
        run_script_within(&target, STOP_SCRIPT, &[&id, mode], "stop the persistent session", STOP_TIMEOUT)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(output.trim() != "kept")
}

// sh のスクリプトと Unix のファイル (symlink・FIFO・権限) を使うテストなので、Unix でだけ走らせる
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, ChildStdout, Command, Stdio};
    use std::sync::mpsc;
    use std::time::Instant;

    // 一時ディレクトリを参照して残っているプロセス (tail -f、claude の代わり) を止めてから消す。
    // ディレクトリを消しても tail -f は開いたファイルを読み続けるので、止めないとテストのたびに残る
    fn cleanup(home: &std::path::Path) {
        let listing = Command::new("ps").args(["-eo", "pid=,args="]).output().unwrap().stdout;
        let home = home.to_string_lossy();
        for line in String::from_utf8_lossy(&listing).lines() {
            let line = line.trim_start();
            if let Some((pid, args)) = line.split_once(' ') {
                if args.contains(home.as_ref()) {
                    let _ = Command::new("kill").arg(pid).status();
                }
            }
        }
        let _ = std::fs::remove_dir_all(home.as_ref());
    }

    fn temp_home(name: &str) -> std::path::PathBuf {
        let home = std::env::temp_dir().join(format!("beckwell-persistent-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    // 接続先の代わりに、手元の sh でスクリプトを動かす
    fn spawn(home: &std::path::Path, argv: &[String]) -> Child {
        Command::new(&argv[0])
            .args(&argv[1..])
            .current_dir(home)
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn run(home: &std::path::Path, body: &str, args: &[&str]) -> std::process::Output {
        let mut argv = vec!["sh".to_string(), "-c".to_string(), script(body), "beckwell-session".to_string()];
        argv.extend(args.iter().map(|a| a.to_string()));
        spawn(home, &argv).wait_with_output().unwrap()
    }

    // 行を別のスレッドで読み、待つ時間に上限を付ける
    fn lines(stdout: ChildStdout) -> mpsc::Receiver<String> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        receiver
    }

    fn read_until(receiver: &mpsc::Receiver<String>, last: &str) -> Vec<String> {
        let mut received = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Ok(line) = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            let done = line == last;
            received.push(line);
            if done {
                return received;
            }
        }
        panic!("did not receive {:?}; got {:?}", last, received);
    }

    // 起動した時にスクリプトが残すものと同じ、PID と起動時刻を書く (スクリプトの started で取る)
    fn record_pid(home: &std::path::Path, directory: &std::path::Path, pid: u32) {
        let started = run(home, "started \"$1\"", &[&pid.to_string()]).stdout;
        std::fs::write(directory.join("started"), started).unwrap();
        std::fs::write(directory.join("pid"), pid.to_string()).unwrap();
    }

    fn agent_pid(home: &std::path::Path, id: &str) -> String {
        std::fs::read_to_string(home.join(".beckwell/sessions").join(id).join("pid")).unwrap().trim().to_string()
    }

    fn is_alive(pid: &str) -> bool {
        Command::new("kill").args(["-0", pid]).status().unwrap().success()
    }

    // ps の照合に通るよう、エージェントの代わりの cat を claude という名前の symlink で起動する
    fn fake_claude(home: &std::path::Path) -> String {
        let path = home.join("claude");
        std::os::unix::fs::symlink("/bin/cat", &path).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn request(id: &str, attach: bool) -> PersistentRequest {
        PersistentRequest { id: id.to_string(), attach }
    }

    #[test]
    fn session_keeps_running_after_disconnect_and_replays_on_attach() {
        // Arrange: 受けた行をそのまま返すエージェントで、新しいセッションを起動して 1 行送る
        let home = temp_home("lifecycle");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000001";
        let argv = session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap();
        let mut first = spawn(&home, &argv);
        let first_lines = lines(first.stdout.take().unwrap());
        read_until(&first_lines, r#"{"type":"beckwell_live"}"#);
        let mut stdin = first.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"assistant","n":1}}"#).unwrap();
        writeln!(stdin, r#"{{"type":"control_response","response":{{"request_id":"r1"}}}}"#).unwrap();
        writeln!(stdin, r#"{{"type":"user","n":1}}"#).unwrap();
        stdin.flush().unwrap();
        read_until(&first_lines, r#"{"type":"user","n":1}"#);

        // Act: 接続を切ってから、繋ぎ直す
        drop(stdin);
        let _ = first.wait();
        // 中継は 1 秒ごとに見張っているので、少し待つと tail も止めて終わっている
        let attach = std::fs::read_to_string(home.join(".beckwell/sessions").join(id).join("attach")).unwrap();
        // 4 欄目以降は tail の起動時刻なので、PID の 3 欄だけを見る
        let relay: Vec<&str> = attach.split_whitespace().take(3).collect();
        let deadline = Instant::now() + Duration::from_secs(5);
        while relay.iter().any(|p| is_alive(p)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        let relay_cleaned_up = !relay.iter().any(|p| is_alive(p));
        let pid = agent_pid(&home, id);
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let second_lines = lines(second.stdout.take().unwrap());
        let replayed = read_until(&second_lines, r#"{"type":"beckwell_live"}"#);
        let mut stdin = second.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"user","n":2}}"#).unwrap();
        stdin.flush().unwrap();
        let live = read_until(&second_lines, r#"{"type":"user","n":2}"#);

        // Assert: エージェントは生き残り、送った応答と利用者のメッセージ・それまでの出力・新しい出力の順に届く
        assert!(relay_cleaned_up);
        assert!(is_alive(&pid));
        assert_eq!(
            replayed,
            [
                r#"{"type":"beckwell_sent","payload":{"type":"control_response","response":{"request_id":"r1"}}}"#,
                r#"{"type":"beckwell_sent","payload":{"type":"user","n":1}}"#,
                r#"{"type":"assistant","n":1}"#,
                r#"{"type":"control_response","response":{"request_id":"r1"}}"#,
                r#"{"type":"user","n":1}"#,
                r#"{"type":"beckwell_live"}"#,
            ]
        );
        assert_eq!(live, [r#"{"type":"user","n":2}"#]);

        // Act: 止める
        drop(stdin);
        let stopped = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();

        // Assert
        assert!(stopped.status.success());
        assert!(!is_alive(&pid));
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        cleanup(&home);
    }

    #[test]
    fn replay_drops_partial_messages_before_the_last_complete_message() {
        // Arrange: ログを直接置き、エージェントの代わりに sleep を動かす
        let home = temp_home("replay");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000002";
        let directory = home.join(".beckwell/sessions").join(id);
        std::fs::create_dir_all(&directory).unwrap();
        let log = [
            r#"{"type":"user","message":{"content":"a"}}"#,
            r#"{"type":"stream_event","n":1}"#,
            r#"{"type":"control_request","request_id":"x"}"#,
            r#"{"type":"stream_event","n":2}"#,
            r#"{"type":"assistant","n":1}"#,
            r#"{"duration_ms":1,"type":"result"}"#,
            r#"{"type":"stream_event","n":3}"#,
        ];
        // 最後の行は書きかけ (改行が無い)
        std::fs::write(directory.join("out.jsonl"), format!("{}\n{{\"type\":\"stream_ev", log.join("\n"))).unwrap();
        std::fs::write(directory.join("in.jsonl"), "").unwrap();
        let sleeper = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        record_pid(&home, &directory, sleeper.id());
        Command::new("mkfifo").arg(directory.join("in")).status().unwrap();
        // 本物の claude と同じく FIFO を読み書きで開いておく (読み手がいないと、中継の入力の転送が FIFO を開くところで止まったまま残る)
        let _fifo = std::fs::OpenOptions::new().read(true).write(true).open(directory.join("in")).unwrap();

        // Act
        let mut child = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(child.stdout.take().unwrap());
        let received = read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        // 書きかけの行が書き終わると、tail から届く
        let mut out = std::fs::OpenOptions::new().append(true).open(directory.join("out.jsonl")).unwrap();
        writeln!(out, "ent\",\"n\":4}}").unwrap();
        let completed = read_until(&receiver, r#"{"type":"stream_event","n":4}"#);

        // Assert: 完成したメッセージより前の差分だけが落ち、他の行の順は変わらない
        assert_eq!(
            received,
            [
                r#"{"type":"user","message":{"content":"a"}}"#,
                r#"{"type":"control_request","request_id":"x"}"#,
                r#"{"type":"assistant","n":1}"#,
                r#"{"duration_ms":1,"type":"result"}"#,
                r#"{"type":"stream_event","n":3}"#,
                r#"{"type":"beckwell_live"}"#,
            ]
        );
        assert_eq!(completed, [r#"{"type":"stream_event","n":4}"#]);
        // 中継を回収してから止める (回収前のゾンビは kill -0 に成功するので、握っていたロックを奪えない。
        // 実際の接続では、中継の親の sshd のセッションがすぐ回収する)
        drop(child.stdin.take());
        let _ = child.kill();
        let _ = child.wait();
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        cleanup(&home);
    }

    fn fake_claude_sleep(home: &std::path::Path) -> std::path::PathBuf {
        let path = home.join("claude-sleep");
        std::os::unix::fs::symlink("/bin/sleep", &path).unwrap();
        path
    }

    #[test]
    fn attach_fails_when_the_session_is_not_running() {
        // Arrange
        let home = temp_home("missing");

        // Act
        let output = spawn(&home, &session_argv(&request("0f1e2d3c-aaaa-bbbb-cccc-000000000003", true), vec![]).unwrap())
            .wait_with_output()
            .unwrap();

        // Assert: フロントは終了コード 3 で、繋ぎ直す先が無いと判断する
        assert_eq!(output.status.code(), Some(3));
        assert!(String::from_utf8_lossy(&output.stderr).contains("is not running"));
        cleanup(&home);
    }

    #[test]
    fn session_end_is_reported_and_cleaned_up() {
        // Arrange: すぐ終わるエージェント
        let home = temp_home("ended");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000004";
        let short = home.join("claude-short");
        std::os::unix::fs::symlink("/usr/bin/true", &short).unwrap();

        // Act
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![short.to_string_lossy().into_owned()]).unwrap());
        let received = read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"beckwell_session_ended"}"#);
        let _ = child.wait();

        // Assert
        assert_eq!(received.last().unwrap(), r#"{"type":"beckwell_session_ended"}"#);
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        cleanup(&home);
    }

    #[test]
    fn list_shows_running_sessions_and_removes_ended_ones() {
        // Arrange: 動いているセッションと、エージェントが終わったセッション
        let home = temp_home("list");
        let root = home.join(".beckwell/sessions");
        let running = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000005");
        let ended = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000006");
        for directory in [&running, &ended] {
            std::fs::create_dir_all(directory).unwrap();
            std::fs::write(directory.join("cwd"), "/work/repo\n").unwrap();
        }
        std::fs::write(
            running.join("out.jsonl"),
            "{\"type\":\"system\"}\n{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n",
        )
        .unwrap();
        let mut sleeper = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        record_pid(&home, &running, sleeper.id());
        std::fs::write(ended.join("pid"), "999999").unwrap();
        // 起動時刻が記録と違うのに PID が生きているセッション (PID の再利用か、照合の誤り)。一覧には出さず、
        // 取り違えていた時に claude を見失わないよう、ディレクトリは消さない。そのプロセスも止めない
        let reused = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000007");
        std::fs::create_dir_all(&reused).unwrap();
        std::fs::write(reused.join("pid"), sleeper.id().to_string()).unwrap();
        std::fs::write(reused.join("started"), "Thu Jan  1 00:00:00 1970\n").unwrap();
        let body = LIST_SCRIPT.replace("MAX", "4000");

        // Act
        let output = run(&home, &body, &[]);

        // Assert
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).lines().map(|l| l.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>(),
            [
                "@@persistent 0f1e2d3c-aaaa-bbbb-cccc-000000000005",
                "@@cwd /work/repo",
                "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}",
            ]
        );
        assert!(!ended.exists());
        assert!(reused.exists());
        assert!(is_alive(&sleeper.id().to_string()));
        let _ = sleeper.kill();
        let _ = sleeper.wait();
        cleanup(&home);
    }

    #[test]
    fn a_line_cut_off_by_a_disconnect_does_not_reach_the_agent() {
        // Arrange: 受けた行をそのまま返すエージェント
        let home = temp_home("partial");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000008";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);

        // Act: 改行の前で切れた行を送ってから切り、繋ぎ直して 1 行送る
        let mut stdin = first.stdin.take().unwrap();
        write!(stdin, r#"{{"type":"user","cut":"#).unwrap();
        stdin.flush().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        drop(stdin);
        let _ = first.wait();
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(second.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        let mut stdin = second.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"user","n":1}}"#).unwrap();
        stdin.flush().unwrap();
        let received = read_until(&receiver, r#"{"type":"user","n":1}"#);

        // Assert: 断片は前に繋がらず、エージェントにも写しにも残らない
        assert_eq!(received, [r#"{"type":"user","n":1}"#]);
        let sent = std::fs::read_to_string(home.join(".beckwell/sessions").join(id).join("in.jsonl")).unwrap();
        assert_eq!(sent, "{\"type\":\"user\",\"n\":1}\n");
        drop(stdin);
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn a_later_connection_takes_over_and_the_earlier_one_ends() {
        // Arrange
        let home = temp_home("takeover");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000009";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let _first_stdin = first.stdin.take().unwrap();

        // Act: 前の接続が繋いだまま、別の接続が繋ぐ
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(second.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        let deadline = Instant::now() + Duration::from_secs(10);
        while first.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        let mut stdin = second.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"user","n":1}}"#).unwrap();
        stdin.flush().unwrap();

        // Assert: 前の接続は終わり、後の接続から送れる
        assert!(first.try_wait().unwrap().is_some());
        assert_eq!(read_until(&receiver, r#"{"type":"user","n":1}"#), [r#"{"type":"user","n":1}"#]);
        drop(stdin);
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn detach_does_not_kill_processes_that_are_not_children_of_the_recorded_relay() {
        // Arrange: 中継が終わった後に PID が別のプロセスに再利用された状態 (親が記録した中継ではない)
        let home = temp_home("detach");
        let directory = home.join(".beckwell/sessions/x");
        std::fs::create_dir_all(&directory).unwrap();
        let mut unrelated = Command::new("sleep").arg("30").spawn().unwrap();
        std::fs::write(directory.join("attach"), format!("1 {} {}\n", unrelated.id(), unrelated.id())).unwrap();

        // Act
        let output = run(&home, "detach \"$root/x\"", &[]);

        // Assert: kill -0 は回収前のゾンビにも成功するので、終わったかは try_wait で見る
        std::thread::sleep(Duration::from_millis(200));
        assert!(output.status.success());
        assert!(unrelated.try_wait().unwrap().is_none());
        assert!(!directory.join("attach").exists());
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        cleanup(&home);
    }

    #[test]
    fn stopping_only_an_unused_session_leaves_one_where_a_message_was_sent() {
        // Arrange: 別のタブが繋いで、利用者のメッセージを送ったセッション
        let home = temp_home("unused");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000a";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        let receiver = lines(child.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        let mut stdin = child.stdin.take().unwrap();
        // JSON の書式 (コロンの後の空白) に依らず、利用者のメッセージと分かること
        writeln!(stdin, r#"{{"type": "user","message":{{"content":"hi"}}}}"#).unwrap();
        stdin.flush().unwrap();
        read_until(&receiver, r#"{"type": "user","message":{"content":"hi"}}"#);
        let pid = agent_pid(&home, id);
        // 誰も繋いでいない状態にする (繋いでいる間は、メッセージの有無に関わらず残す)
        drop(stdin);
        let _ = child.wait();

        // Act
        let kept = run(&home, STOP_SCRIPT, &[id, "unused"]);
        let alive_after_unused_stop = is_alive(&pid);
        let stopped = run(&home, STOP_SCRIPT, &[id, "all"]);

        // Assert
        assert_eq!(String::from_utf8_lossy(&kept.stdout).trim(), "kept");
        assert!(alive_after_unused_stop);
        assert_eq!(String::from_utf8_lossy(&stopped.stdout).trim(), "stopped");
        assert!(!is_alive(&pid));
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        cleanup(&home);
    }

    #[test]
    fn unused_stop_ends_a_session_without_messages() {
        // Arrange
        let home = temp_home("unused-empty");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000b";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let pid = agent_pid(&home, id);
        // タブを閉じた (中継は 1 秒ほどで終わる)。中継は回収しておく (回収前のゾンビは kill -0 に成功し、繋いだままに見える。
        // 実際の接続では、中継の親の sshd のセッションがすぐ回収する)
        drop(child.stdin.take());
        let _ = child.wait();

        // Act
        let output = run(&home, STOP_SCRIPT, &[id, "unused"]);

        // Assert
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "stopped");
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        assert!(!is_alive(&pid));
        cleanup(&home);
    }

    #[test]
    fn unused_stop_ignores_a_leftover_attach_whose_pid_was_reused() {
        // Arrange: 切れた中継が残した attach の PID を、無関係のプロセスが使っている
        let home = temp_home("unused-reused");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000014";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let pid = agent_pid(&home, id);
        drop(child.stdin.take());
        let _ = child.wait();
        let mut unrelated = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        std::fs::write(home.join(".beckwell/sessions").join(id).join("attach"), format!("{} 1 2 x\n", unrelated.id())).unwrap();

        // Act
        let output = run(&home, STOP_SCRIPT, &[id, "unused"]);

        // Assert
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "stopped");
        assert!(!is_alive(&pid));
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        cleanup(&home);
    }

    #[test]
    fn unused_stop_keeps_a_session_someone_is_connected_to() {
        // Arrange: 別のタブが繋いでいる (まだ何も送っていない)
        let home = temp_home("unused-connected");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000d";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let pid = agent_pid(&home, id);

        // Act
        let output = run(&home, STOP_SCRIPT, &[id, "unused"]);

        // Assert
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "kept");
        assert!(is_alive(&pid));
        drop(child.stdin.take());
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = child.wait();
        cleanup(&home);
    }

    #[test]
    fn a_line_sent_right_after_connecting_reaches_the_agent() {
        // Arrange / Act: アプリと同じく、繋いだ直後 (再生の終わりを待たずに) 送る
        let home = temp_home("early");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000e";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"control_request","request_id":"initialize"}}"#).unwrap();
        stdin.flush().unwrap();
        let received = read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"control_request","request_id":"initialize"}"#);

        // Assert: 届き、接続も切れていない
        assert_eq!(received.last().unwrap(), r#"{"type":"control_request","request_id":"initialize"}"#);
        assert!(child.try_wait().unwrap().is_none());
        drop(stdin);
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = child.wait();
        cleanup(&home);
    }

    #[test]
    fn a_lock_left_by_a_dead_relay_is_taken_at_once() {
        // Arrange: 中継がロックを握ったまま死んだ状態
        let home = temp_home("lock");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000c";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let lock = home.join(".beckwell/sessions").join(id).join("lock");
        // 中継は beckwell_live を出した後にロックを放す
        let deadline = Instant::now() + Duration::from_secs(5);
        while lock.symlink_metadata().is_ok() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::os::unix::fs::symlink("999999:0", &lock).unwrap();

        // Act
        let started = Instant::now();
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        read_until(&lines(second.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);

        // Assert: 10 秒の待ちを経ずに繋がる
        assert!(started.elapsed() < Duration::from_secs(5));
        drop(first.stdin.take());
        drop(second.stdin.take());
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = first.wait();
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn a_lock_whose_owner_pid_was_reused_is_taken_at_once() {
        // Arrange: ロックの持ち主の PID が、別のプロセス (起動時刻が違う) に使われている
        let home = temp_home("lock-reused");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000f";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let lock = home.join(".beckwell/sessions").join(id).join("lock");
        let deadline = Instant::now() + Duration::from_secs(5);
        while lock.symlink_metadata().is_ok() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut unrelated = Command::new("sleep").arg("30").spawn().unwrap();
        std::os::unix::fs::symlink(format!("{}:not-its-start-time", unrelated.id()), &lock).unwrap();

        // Act
        let started = Instant::now();
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        read_until(&lines(second.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);

        // Assert: 待たずに奪い、そのプロセスは止めない
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(unrelated.try_wait().unwrap().is_none());
        drop(first.stdin.take());
        drop(second.stdin.take());
        let _ = first.wait();
        let _ = second.wait();
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        cleanup(&home);
    }

    #[test]
    fn detach_kills_the_recorded_tail_only_when_its_start_time_matches() {
        // Arrange: 親 (記録した中継の sh の代わり) と子 (tail の代わり) の組を 2 つ
        let home = temp_home("detach-start");
        let directory = home.join(".beckwell/sessions/x");
        std::fs::create_dir_all(&directory).unwrap();
        let pair = || {
            let mut parent = Command::new("sh").args(["-c", "sleep 30 & echo $!; wait"]).stdout(Stdio::piped()).spawn().unwrap();
            let mut line = String::new();
            BufReader::new(parent.stdout.take().unwrap()).read_line(&mut line).unwrap();
            (parent, line.trim().to_string())
        };
        let (mut reused_parent, reused_child) = pair();
        let (mut recorded_parent, recorded_child) = pair();
        let started_of = |pid: &str| String::from_utf8(run(&home, "started \"$1\"", &[pid]).stdout).unwrap().trim().to_string();

        // Act: 起動時刻が違う記録 (PID が親子ごと再利用された) と、合っている記録
        std::fs::write(directory.join("attach"), format!("{} _ {} not-its-start-time\n", reused_parent.id(), reused_child)).unwrap();
        run(&home, "detach \"$root/x\"", &[]);
        std::fs::write(directory.join("attach"), format!("{} _ {} {}\n", recorded_parent.id(), recorded_child, started_of(&recorded_child))).unwrap();
        run(&home, "detach \"$root/x\"", &[]);
        std::thread::sleep(Duration::from_millis(300));

        // Assert: kill -0 は回収前のゾンビにも成功するので、ps の状態で見る
        let state = |pid: &str| String::from_utf8(Command::new("ps").args(["-p", pid, "-o", "stat="]).output().unwrap().stdout).unwrap().trim().to_string();
        assert!(!state(&reused_child).is_empty() && !state(&reused_child).starts_with('Z'));
        assert!(state(&recorded_child).is_empty() || state(&recorded_child).starts_with('Z'));
        for parent in [&mut reused_parent, &mut recorded_parent] {
            let _ = parent.kill();
            let _ = parent.wait();
        }
        let _ = Command::new("kill").arg(&reused_child).status();
        cleanup(&home);
    }

    #[test]
    fn list_orders_sessions_by_their_latest_output() {
        // Arrange: 先に作ったセッションに、後から出力が書き足された
        let home = temp_home("list-order");
        let root = home.join(".beckwell/sessions");
        let mut sleeper = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        let older = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000010");
        let newer = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000011");
        for directory in [&older, &newer] {
            std::fs::create_dir_all(directory).unwrap();
            std::fs::write(directory.join("out.jsonl"), "{\"type\":\"system\"}\n").unwrap();
            record_pid(&home, directory, sleeper.id());
            std::thread::sleep(Duration::from_millis(1100));
        }
        let mut out = std::fs::OpenOptions::new().append(true).open(older.join("out.jsonl")).unwrap();
        writeln!(out, "{{\"type\":\"assistant\"}}").unwrap();
        drop(out);

        // Act
        let output = run(&home, &LIST_SCRIPT.replace("MAX", "4000"), &[]);

        // Assert
        let ids: Vec<String> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|l| l.strip_prefix("@@persistent ").map(|r| r.split(' ').next().unwrap().to_string()))
            .collect();
        assert_eq!(ids, ["0f1e2d3c-aaaa-bbbb-cccc-000000000010", "0f1e2d3c-aaaa-bbbb-cccc-000000000011"]);
        let _ = sleeper.kill();
        let _ = sleeper.wait();
        cleanup(&home);
    }

    #[test]
    fn list_leaves_an_ended_session_to_its_connected_relay() {
        // Arrange: 繋いでいる間に claude が終わり、中継が最後の出力を流し切るのを待っている
        let home = temp_home("list-relay");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000013";
        let sleeper = fake_claude_sleep(&home).to_string_lossy().into_owned();
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![sleeper, "1".to_string()]).unwrap());
        let receiver = lines(child.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        std::thread::sleep(Duration::from_millis(2000));

        // Act: 別のタブが一覧を引く
        run(&home, &LIST_SCRIPT.replace("MAX", "4000"), &[]);

        // Assert: ディレクトリは中継が片付けるまで残り、中継は終わりを知らせる
        assert!(home.join(".beckwell/sessions").join(id).exists());
        assert_eq!(read_until(&receiver, r#"{"type":"beckwell_session_ended"}"#).last().unwrap(), r#"{"type":"beckwell_session_ended"}"#);
        drop(child.stdin.take());
        let _ = child.wait();
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        cleanup(&home);
    }

    #[test]
    fn attach_replays_a_line_the_previous_forwarder_is_still_writing() {
        // Arrange: 前の転送が、FIFO に渡した行を in.jsonl に写す前 (wlock を握っている)
        let home = temp_home("wlock");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000015";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        drop(first.stdin.take());
        let _ = first.wait();
        let directory = home.join(".beckwell/sessions").join(id);
        let mut writer = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        let started = String::from_utf8(run(&home, "started \"$1\"", &[&writer.id().to_string()]).stdout).unwrap();
        std::os::unix::fs::symlink(format!("{}:{}", writer.id(), started.trim()), directory.join("wlock")).unwrap();

        // Act: 繋いだ後で、前の転送が写し終えて wlock を放す
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(second.stdout.take().unwrap());
        std::thread::sleep(Duration::from_millis(600));
        std::fs::write(directory.join("in.jsonl"), "{\"type\":\"user\",\"n\":1}\n").unwrap();
        std::fs::remove_file(directory.join("wlock")).unwrap();
        let replayed = read_until(&receiver, r#"{"type":"beckwell_live"}"#);

        // Assert
        assert_eq!(replayed.first().unwrap(), r#"{"type":"beckwell_sent","payload":{"type":"user","n":1}}"#);
        let _ = writer.kill();
        let _ = writer.wait();
        drop(second.stdin.take());
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn list_leaves_a_session_whose_lock_is_held_by_a_live_process() {
        // Arrange: claude は終わっているが、繋ぐ途中の中継 (再生中で attach がまだ無い) が lock を握っている
        let home = temp_home("list-lock");
        let directory = home.join(".beckwell/sessions/0f1e2d3c-aaaa-bbbb-cccc-000000000016");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("out.jsonl"), "{\"type\":\"result\"}\n").unwrap();
        let mut ended = Command::new("true").spawn().unwrap();
        let _ = ended.wait();
        record_pid(&home, &directory, ended.id());
        let mut holder = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        let started = String::from_utf8(run(&home, "started \"$1\"", &[&holder.id().to_string()]).stdout).unwrap();
        std::os::unix::fs::symlink(format!("{}:{}", holder.id(), started.trim()), directory.join("lock")).unwrap();

        // Act
        run(&home, &LIST_SCRIPT.replace("MAX", "4000"), &[]);
        let kept = directory.join("out.jsonl").exists();
        let _ = holder.kill();
        let _ = holder.wait();
        run(&home, &LIST_SCRIPT.replace("MAX", "4000"), &[]);

        // Assert: 握っている間は残し、放した (握った sh が終わった) 後は片付ける
        assert!(kept);
        assert!(!directory.exists());
        cleanup(&home);
    }

    #[test]
    fn a_write_lock_left_by_a_killed_forwarder_does_not_block_input() {
        // Arrange: 書いている途中で止められた転送の wlock が残っている
        let home = temp_home("wlock-stale");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000017";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        drop(first.stdin.take());
        let _ = first.wait();
        let mut killed = Command::new("true").spawn().unwrap();
        let _ = killed.wait();
        std::os::unix::fs::symlink(format!("{}:x", killed.id()), home.join(".beckwell/sessions").join(id).join("wlock")).unwrap();

        // Act: 繋いで 1 行送る
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(second.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        let mut stdin = second.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"user","n":3}}"#).unwrap();
        stdin.flush().unwrap();

        // Assert: エージェントに届く (fake_claude はそのまま返す)
        assert_eq!(read_until(&receiver, r#"{"type":"user","n":3}"#).last().unwrap(), r#"{"type":"user","n":3}"#);
        drop(stdin);
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn attach_fails_while_a_live_forwarder_keeps_the_write_lock() {
        // Arrange: 生きている転送が wlock を握ったまま放さない
        let home = temp_home("wlock-busy");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000018";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        drop(first.stdin.take());
        let _ = first.wait();
        let mut writer = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        let started = String::from_utf8(run(&home, "started \"$1\"", &[&writer.id().to_string()]).stdout).unwrap();
        std::os::unix::fs::symlink(format!("{}:{}", writer.id(), started.trim()), home.join(".beckwell/sessions").join(id).join("wlock")).unwrap();

        // Act
        let output = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap()).wait_with_output().unwrap();

        // Assert: live にせず、busy で終わる
        assert_eq!(output.status.code(), Some(5));
        assert!(!String::from_utf8_lossy(&output.stdout).contains("beckwell_live"));
        let _ = writer.kill();
        let _ = writer.wait();
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        cleanup(&home);
    }

    #[test]
    fn a_connected_tab_is_told_when_another_tab_ends_the_session() {
        // Arrange: 繋いでいる接続
        let home = temp_home("ended-elsewhere");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000012";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        let receiver = lines(child.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);

        // Act: 別のタブが終わらせる
        let stopped = run(&home, STOP_SCRIPT, &[id, "all"]);

        // Assert: 繋いでいる接続に、終わったことが届く
        assert_eq!(String::from_utf8_lossy(&stopped.stdout).trim(), "stopped");
        assert_eq!(read_until(&receiver, r#"{"type":"beckwell_session_ended"}"#).last().unwrap(), r#"{"type":"beckwell_session_ended"}"#);
        drop(child.stdin.take());
        let _ = child.wait();
        cleanup(&home);
    }

    #[test]
    fn session_argv_rejects_ids_that_could_escape_the_directory() {
        // Arrange / Act / Assert
        assert!(session_argv(&request("../x", true), vec![]).is_err());
        assert!(session_argv(&request("-rf", true), vec![]).is_err());
        let argv = session_argv(&request("abc", false), vec!["claude".into(), "-p".into()]).unwrap();
        assert_eq!(&argv[3..], ["beckwell-session", "new", "abc", "claude", "-p"]);
    }
}
