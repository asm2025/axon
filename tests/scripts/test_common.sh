#!/usr/bin/env bash
# Tests for scripts/lib/common.{sh,ps1}, run through the call-common driver.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

assert_rc() {
  t_eq "$expected_rc" "$RC" "$HALF $label: exit code"
}

assert_out() {
  t_eq "$expected_out" "$(cat "$OUT")" "$HALF $label: output"
}

assert_rc_out() {
  assert_rc
  assert_out
}

assert_err_match() {
  t_match "$expected_err" "$(cat "$ERR")" "$HALF $label: stderr"
}

assert_rc_err() {
  assert_rc
  assert_err_match
}

env_accepts_the_three() {
  local e
  t_sandbox
  for e in development qa production; do
    twin tests/scripts/fixtures/call-common env "$e"
    each_half check_env_ok
  done
}

check_env_ok() {
  t_eq 0 "$RC" "$HALF exit for '$e'"
  t_eq "$e" "$(cat "$OUT")" "$HALF value for '$e'"
}

env_rejects_others() {
  local e
  t_sandbox
  for e in dev Production staging ''; do
    twin tests/scripts/fixtures/call-common env "$e"
    each_half check_env_bad
  done
}

check_env_bad() {
  local expected_script="./call-common.sh"
  if [ "$HALF" = ps ]; then
    expected_script="./call-common.ps1"
  fi
  t_eq 2 "$RC" "$HALF exit for '$e'"
  t_match "unknown environment" "$(cat "$ERR")" "$HALF error for '$e'"
  t_match "Run '$expected_script help' for usage\." "$(cat "$ERR")" "$HALF usage script name for '$e'"
}

vault_get_reads_data() {
  t_sandbox
  printf '%s' $'# KEY=c\nOTHERKEY=x\nKEY=a=b\r\nKEY=second\nEVIL=$(touch pwned)\nLAST=end' \
    > "$T_TMP/cwd/vault-read.env"

  twin tests/scripts/fixtures/call-common vault-get vault-read.env KEY
  expected_rc=0; expected_out="a=b"; label="vault-get KEY"
  each_half assert_rc_out

  twin tests/scripts/fixtures/call-common vault-get vault-read.env EVIL
  expected_rc=0; expected_out='$(touch pwned)'; label="vault-get EVIL"
  each_half check_vg_evil

  twin tests/scripts/fixtures/call-common vault-get vault-read.env LAST
  expected_rc=0; expected_out="end"; label="vault-get LAST"
  each_half assert_rc_out

  twin tests/scripts/fixtures/call-common vault-get vault-read.env MISSING
  expected_rc=1; label="vault-get MISSING"
  each_half assert_rc

  twin tests/scripts/fixtures/call-common vault-get vault-missing.env KEY
  expected_rc=1; label="vault-get missing file"
  each_half assert_rc
}

check_vg_evil() {
  assert_rc_out
  t_no_file "$T_TMP/cwd/pwned"
  t_no_file "$SB/pwned"
}

vault_get_skips_bom() {
  t_sandbox
  printf '\357\273\277KEY=bom\n' > "$T_TMP/cwd/vault-bom.env"
  twin tests/scripts/fixtures/call-common vault-get vault-bom.env KEY
  expected_rc=0; expected_out="bom"; label="vault-get BOM"
  each_half assert_rc_out
}

base62_shape() {
  t_sandbox
  twin tests/scripts/fixtures/call-common base62 43
  each_half base62_first
  twin tests/scripts/fixtures/call-common base62 43
  each_half base62_second
  twin tests/scripts/fixtures/call-common base62 32
  each_half base62_32
}

base62_first() {
  local v
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF base62 43 exit"
  t_match '^[0-9A-Za-z]{43}$' "$v" "$HALF base62 43 shape"
  printf '%s' "$v" > "$T_TMP/first-$HALF"
}

base62_second() {
  local v prev
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF second base62 43 exit"
  t_match '^[0-9A-Za-z]{43}$' "$v" "$HALF second base62 43 shape"
  prev=$(cat "$T_TMP/first-$HALF")
  t_true "$HALF two base62 43 draws differ" test "$v" != "$prev"
}

base62_32() {
  local v
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF base62 32 exit"
  t_match '^[0-9A-Za-z]{32}$' "$v" "$HALF base62 32 shape"
}

base62_covers_alphabet() {
  t_sandbox
  twin tests/scripts/fixtures/call-common base62 4000
  each_half check_base62_alphabet
}

check_base62_alphabet() {
  local v missing ch
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF base62 4000 exit"
  t_eq 4000 "${#v}" "$HALF base62 4000 length"
  t_match '^[0-9A-Za-z]*$' "$v" "$HALF base62 4000 shape"
  missing=""
  for ch in 0 1 2 3 4 5 6 7 8 9 A B C D E F G H I J K L M N O P Q R S T U V W X Y Z \
            a b c d e f g h i j k l m n o p q r s t u v w x y z; do
    case "$v" in
      *"$ch"*) ;;
      *) missing="$missing$ch" ;;
    esac
  done
  t_eq "" "$missing" "$HALF base62 alphabet missing symbols"
}

base64_shape() {
  t_sandbox
  twin tests/scripts/fixtures/call-common base64 32
  each_half check_base64
}

check_base64() {
  local v len decoded_len
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF base64 32 exit"
  len=${#v}
  t_eq 44 "$len" "$HALF base64 32 length"
  t_match '^[A-Za-z0-9+/]{42}[AEIMQUYcgkosw048]=$' "$v" "$HALF base64 32 shape"
  decoded_len=$(printf '%s' "$v" | base64 -d | wc -c | tr -d '[:space:]')
  t_eq 32 "$decoded_len" "$HALF base64 32 decoded bytes"
}

sha256_known_vector() {
  t_sandbox
  printf 'abc' > "$T_TMP/cwd/sha-abc.txt"
  twin tests/scripts/fixtures/call-common sha256 sha-abc.txt
  expected_rc=0
  expected_out="ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
  label="sha256 abc"
  each_half assert_rc_out

  printf 'abc' > "$T_TMP/cwd/-dash.txt"
  twin tests/scripts/fixtures/call-common sha256 -dash.txt
  expected_rc=0
  expected_out="ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
  label="sha256 leading dash"
  each_half assert_rc_out
}

relative_paths_follow_cwd() {
  t_sandbox
  mkdir -p "$T_TMP/cwd/sub [1]"
  printf 'KEY=nested\n' > "$T_TMP/cwd/sub [1]/nested.env"
  printf 'abc' > "$T_TMP/cwd/sub [1]/abc.txt"

  twin tests/scripts/fixtures/call-common cwd-vault-get "sub [1]" nested.env KEY
  expected_rc=0; expected_out="nested"; label="cwd-vault-get relative path"
  each_half assert_rc_out

  twin tests/scripts/fixtures/call-common cwd-sha256 "sub [1]" abc.txt
  expected_rc=0
  expected_out="ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
  label="cwd-sha256 relative path"
  each_half assert_rc_out
}

find_7z_prefers_override() {
  t_sandbox
  TWIN_AXON_7Z=/some/7z
  twin tests/scripts/fixtures/call-common find-7z
  unset TWIN_AXON_7Z
  expected_rc=0; expected_out="/some/7z"; label="find-7z override"
  each_half assert_rc_out

  twin tests/scripts/fixtures/call-common find-7z
  each_half check_fake_7z_path
}

check_fake_7z_path() {
  local v
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF find-7z exit"
  case "$v" in
    */fakes/7z|*/fakes/7z.ps1|*\\fakes\\7z|*\\fakes\\7z.ps1) ;;
    *) t_fail "$HALF find-7z: expected a path under fakes/ ending in 7z or 7z.ps1, actual '$v'" ;;
  esac
}

find_7z_ignores_user_override() {
  t_sandbox
  export AXON_7Z=/some/7z
  twin tests/scripts/fixtures/call-common find-7z
  each_half check_fake_7z_path
}

password_from_pipe() {
  t_sandbox

  TWIN_STDIN=$'s3cret\r\n'
  twin tests/scripts/fixtures/call-common password
  expected_rc=0; expected_out="s3cret"; label="password CRLF"
  each_half assert_rc_out
  each_half check_password_prompt

  TWIN_STDIN=$'  two words \n'
  twin tests/scripts/fixtures/call-common password
  expected_rc=0; expected_out='  two words '; label="password spaces"
  each_half assert_rc_out

  TWIN_STDIN='s3cret'
  twin tests/scripts/fixtures/call-common password
  expected_rc=0; expected_out="s3cret"; label="password without trailing newline"
  each_half assert_rc_out

  TWIN_STDIN=''
  twin tests/scripts/fixtures/call-common password
  expected_rc=1; expected_err="no password given"; label="password empty stdin"
  each_half assert_rc_err

  TWIN_STDIN=$'\n'
  twin tests/scripts/fixtures/call-common password
  expected_rc=1; expected_err="no password given"; label="password blank line"
  each_half assert_rc_err

  TWIN_STDIN=$'p\xC3\xA4ss\n'
  twin tests/scripts/fixtures/call-common password
  expected_rc=1; expected_err="printable ASCII"; label="password non-ASCII"
  each_half assert_rc_err
}

check_password_prompt() {
  t_eq "Password: " "$(cat "$ERR")" "$HALF password prompt format"
}

t_case env_accepts_the_three env_accepts_the_three
t_case env_rejects_others env_rejects_others
t_case vault_get_reads_data vault_get_reads_data
t_case vault_get_skips_bom vault_get_skips_bom
t_case base62_shape base62_shape
t_case base62_covers_alphabet base62_covers_alphabet
t_case base64_shape base64_shape
t_case sha256_known_vector sha256_known_vector
t_case relative_paths_follow_cwd relative_paths_follow_cwd
t_case find_7z_prefers_override find_7z_prefers_override
t_case find_7z_ignores_user_override find_7z_ignores_user_override
t_case password_from_pipe password_from_pipe
t_done
