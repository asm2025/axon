#!/usr/bin/env bash
# Tests for vault pack, check and unpack against a real 7-Zip. Both halves run
# through the 7z fake, which logs the call and forwards it to the real binary.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

REAL_7Z=$(
  (
    unset AXON_7Z
    PATH=$(printf '%s' "$PATH" | tr ':' '\n' | grep -v 'tests/scripts/fakes' | paste -sd ':' -)
    export PATH
    . "$REPO/scripts/lib/common.sh"
    axon_find_7z
  ) 2>/dev/null || true
)
if [ -z "$REAL_7Z" ]; then
  if [ -n "${CI:-}" ]; then
    printf '7-Zip not found and CI is set\n' >&2
    exit 1
  fi
  t_skip "7-Zip not found"
fi
export AXON_FAKE_REAL_7Z="$REAL_7Z"

PW=Vault-Test-Pass-7731
PW2=Vault-Test-Next-1189
PW3=' Spaced pass 42 '

z7() {
  local sb=$1 password=$2
  shift 2
  ( cd "$sb" && printf '%s\n' "$password" | "$REAL_7Z" "$@" 2>&1 )
}

file_sha() {
  ( . "$REPO/scripts/lib/common.sh"; axon_sha256 "$1" )
}

file_mode() {
  stat -c '%a' "$1" 2>/dev/null || stat -f '%Lp' "$1"
}

is_windows_host() {
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) return 0 ;;
    *) return 1 ;;
  esac
}

init_and_pack() {
  twin vault init
  printf -v TWIN_STDIN '%s\n' "$PW" "$PW"
  twin_continue vault pack
}

edit_axon() {
  printf '# edited\n' >> "$SB/!ref/vault/development/axon.env"
}

remove_vault_dir() {
  rm -rf "$SB/!ref/vault"
}

remove_archive_only_files() {
  rm -f "$SB/!ref/vault/qa/postgres.env"
  rm -rf "$SB/!ref/vault/production"
}

save_archive_sha() {
  file_sha "$SB/!ref/vault.7z" > "$T_TMP/archive-sha-$HALF"
}

check_archive_sha_unchanged() {
  t_eq "$(cat "$T_TMP/archive-sha-$HALF")" "$(file_sha "$SB/!ref/vault.7z")" "$HALF archive hash unchanged"
}

check_matches() {
  t_eq 0 "$RC" "$HALF check exit"
  t_eq "the vault matches !ref/vault.7z" "$(cat "$OUT")" "$HALF check output"
}

check_archive_lists_and_hides() {
  local out rc
  out=$(z7 "$SB" "" l '!ref/vault.7z')
  rc=$?
  t_true "$HALF empty password list fails" test "$rc" -ne 0
  t_not_contains "postgres.env" "$out" "$HALF empty password hides file names"
  out=$(z7 "$SB" "$PW" l -slt '!ref/vault.7z')
  rc=$?
  t_eq 0 "$rc" "$HALF password list succeeds"
  out=$(printf '%s' "$out" | tr '\\' '/')
  t_match 'development/postgres\.env' "$out" "$HALF lists development/postgres.env"
  t_match 'qa/axon\.env' "$out" "$HALF lists qa/axon.env"
  t_match 'production/axon\.env' "$out" "$HALF lists production/axon.env"
}

pack_first_archive() {
  t_sandbox
  init_and_pack
  each_half check_pack_first
}

check_pack_first() {
  t_eq 0 "$RC" "$HALF pack exit"
  t_eq "packed 7 files into !ref/vault.7z" "$(cat "$OUT")" "$HALF pack message"
  t_file "$SB/!ref/vault.7z"
  t_no_file "$SB/!tmp/vault-work"
  t_eq ".gitkeep" "$(ls -A "$SB/!tmp")" "$HALF only .gitkeep remains in !tmp"
  check_archive_lists_and_hides
  t_not_contains "$PW" "$(cat "$OUT")" "$HALF stdout leaks password"
  t_not_contains "$PW" "$(cat "$ERR")" "$HALF stderr leaks password"
  t_eq "New vault password: Repeat new vault password: " "$(cat "$ERR")" "$HALF pack first prompts"
  t_not_contains "$PW" "$(cat "$SH_LOG")" "$HALF bash log leaks password"
  t_not_contains "$PW" "$(cat "$PS_LOG")" "$HALF PowerShell log leaks password"
}

pack_password_with_spaces() {
  t_sandbox
  twin vault init
  printf -v TWIN_STDIN '%s\n' "$PW3" "$PW3"
  twin_continue vault pack
  each_half check_pack_spaces
}

check_pack_spaces() {
  local rc
  t_eq 0 "$RC" "$HALF pack spaces exit"
  t_eq "packed 7 files into !ref/vault.7z" "$(cat "$OUT")" "$HALF pack spaces message"
  z7 "$SB" "$PW3" t '!ref/vault.7z' >/dev/null 2>&1
  rc=$?
  t_eq 0 "$rc" "$HALF spaced password opens archive"
  z7 "$SB" "Spaced pass 42" t '!ref/vault.7z' >/dev/null 2>&1
  rc=$?
  t_true "$HALF trimmed password fails" test "$rc" -ne 0
}

pack_first_mismatch() {
  t_sandbox
  twin vault init
  printf -v TWIN_STDIN '%s\n' "$PW" "other"
  twin_continue vault pack
  each_half check_pack_mismatch
}

check_pack_mismatch() {
  t_eq 1 "$RC" "$HALF mismatch exit"
  t_match "passwords differ" "$(cat "$ERR")" "$HALF mismatch error"
  t_no_file "$SB/!ref/vault.7z"
}

pack_without_input_fails() {
  t_sandbox
  twin vault init
  TWIN_STDIN=''
  twin_continue vault pack
  each_half check_pack_no_input
}

check_pack_no_input() {
  t_eq 1 "$RC" "$HALF no-input exit"
  t_match "no password given" "$(cat "$ERR")" "$HALF no-input error"
  t_no_file "$SB/!ref/vault.7z"
}

pack_refuses_non_ascii() {
  t_sandbox
  twin vault init
  TWIN_STDIN=$'p\xC3\xA4ss\np\xC3\xA4ss\n'
  twin_continue vault pack
  each_half check_pack_non_ascii
}

check_pack_non_ascii() {
  t_eq 1 "$RC" "$HALF non-ASCII exit"
  t_match "printable ASCII" "$(cat "$ERR")" "$HALF non-ASCII error"
  t_no_file "$SB/!ref/vault.7z"
}

pack_nothing() {
  t_sandbox
  printf -v TWIN_STDIN '%s\n' "$PW" "$PW"
  twin vault pack
  each_half check_pack_nothing
}

check_pack_nothing() {
  t_eq 1 "$RC" "$HALF nothing exit"
  t_match "nothing to pack" "$(cat "$ERR")" "$HALF nothing error"
  t_no_file "$SB/!ref/vault.7z"
}

pack_only_development() {
  t_sandbox
  twin vault init development
  printf -v TWIN_STDIN '%s\n' "$PW" "$PW"
  twin_continue vault pack
  each_half check_pack_only_development
}

check_pack_only_development() {
  t_eq 0 "$RC" "$HALF only development exit"
  t_eq "packed 3 files into !ref/vault.7z" "$(cat "$OUT")" "$HALF only development message"
  t_file "$SB/!ref/vault.7z"
}

pack_wrong_password_keeps_archive() {
  t_sandbox
  init_and_pack
  each_half edit_axon
  each_half save_archive_sha
  printf -v TWIN_STDIN '%s\n' "wrong"
  twin_continue vault pack
  each_half check_wrong_pack_kept_archive
}

check_wrong_pack_kept_archive() {
  t_eq 1 "$RC" "$HALF wrong-password pack exit"
  t_match "wrong password or damaged archive" "$(cat "$ERR")" "$HALF wrong-password pack error"
  check_archive_sha_unchanged
  t_no_file "$SB/!tmp/vault-work"
}

repack_then_check() {
  t_sandbox
  init_and_pack
  each_half edit_axon
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault pack
  each_half check_repack
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault check
  each_half check_matches
}

check_repack() {
  t_eq 0 "$RC" "$HALF repack exit"
  t_eq "Vault password: " "$(cat "$ERR")" "$HALF repack prompt"
  t_match 'differs: development/axon\.env' "$(cat "$OUT")" "$HALF repack reports difference"
  t_match 'packed 7 files into !ref/vault\.7z' "$(cat "$OUT")" "$HALF repack message"
}

pack_refuses_files_only_in_archive() {
  t_sandbox
  init_and_pack
  each_half remove_archive_only_files
  each_half save_archive_sha
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault pack
  each_half check_refuse_drop
}

check_refuse_drop() {
  local out
  out=$(cat "$OUT")
  t_eq 1 "$RC" "$HALF refuse drop exit"
  t_match 'only in archive: production/axon\.env' "$out" "$HALF names production/axon.env"
  t_match 'only in archive: qa/postgres\.env' "$out" "$HALF names qa/postgres.env"
  t_match "run vault unpack first" "$(cat "$ERR")" "$HALF refuse drop error"
  check_archive_sha_unchanged
  t_no_file "$SB/!tmp/vault-work"
}

pack_force_drops_them() {
  t_sandbox
  init_and_pack
  each_half remove_archive_only_files
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault pack --force
  each_half check_force_drop
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault check
  each_half check_matches
  each_half check_archive_lacks_dropped
}

check_force_drop() {
  t_eq 0 "$RC" "$HALF force drop exit"
  t_match 'packed 4 files into !ref/vault\.7z' "$(cat "$OUT")" "$HALF force drop message"
}

check_archive_lacks_dropped() {
  local out
  out=$(z7 "$SB" "$PW" l -slt '!ref/vault.7z' | tr '\\' '/')
  t_not_contains "qa/postgres.env" "$out" "$HALF archive lacks qa/postgres.env"
  t_not_contains "production/axon.env" "$out" "$HALF archive lacks production/axon.env"
}

init_then_pack_after_clone() {
  t_sandbox
  init_and_pack
  each_half remove_vault_dir
  twin_continue vault init
  each_half check_clone_init_refused
  twin_continue vault init development --force
  each_half check_clone_init_forced
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault pack
  each_half check_clone_pack_refused
}

check_clone_init_refused() {
  t_eq 1 "$RC" "$HALF clone init exit"
  t_match "run vault unpack first" "$(cat "$ERR")" "$HALF clone init error"
  t_no_file "$SB/!ref/vault"
}

check_clone_init_forced() {
  t_eq 0 "$RC" "$HALF clone forced init exit"
  t_file "$SB/!ref/vault/development/postgres.env"
}

check_clone_pack_refused() {
  t_eq 1 "$RC" "$HALF clone pack exit"
  t_match "run vault unpack first" "$(cat "$ERR")" "$HALF clone pack error"
  t_match 'only in archive: qa/postgres\.env' "$(cat "$OUT")" "$HALF clone pack names qa/postgres.env"
}

new_password() {
  t_sandbox
  init_and_pack
  printf -v TWIN_STDIN '%s\n' "$PW" "$PW2" "$PW2"
  twin_continue vault pack --new-password
  each_half check_new_password
}

check_new_password() {
  local rc
  t_eq 0 "$RC" "$HALF new password exit"
  t_eq "Current vault password: New vault password: Repeat new vault password: " "$(cat "$ERR")" "$HALF new password prompts"
  t_eq "packed 7 files into !ref/vault.7z" "$(cat "$OUT")" "$HALF new password message"
  z7 "$SB" "$PW" t '!ref/vault.7z' >/dev/null 2>&1
  rc=$?
  t_true "$HALF old password fails" test "$rc" -ne 0
  z7 "$SB" "$PW2" t '!ref/vault.7z' >/dev/null 2>&1
  rc=$?
  t_eq 0 "$rc" "$HALF new password opens archive"
}

new_password_mismatch() {
  t_sandbox
  init_and_pack
  each_half save_archive_sha
  printf -v TWIN_STDIN '%s\n' "$PW" "$PW2" "other"
  twin_continue vault pack --new-password
  each_half check_new_password_mismatch
}

check_new_password_mismatch() {
  t_eq 1 "$RC" "$HALF new password mismatch exit"
  t_match "passwords differ" "$(cat "$ERR")" "$HALF new password mismatch error"
  check_archive_sha_unchanged
}

check_reports_differences() {
  t_sandbox
  init_and_pack
  each_half modify_for_check
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault check
  each_half check_diff_report
}

modify_for_check() {
  printf '# edited\n' >> "$SB/!ref/vault/development/axon.env"
  rm -f "$SB/!ref/vault/qa/postgres.env"
  printf 'X=1\n' > "$SB/!ref/vault/production/extra.env"
}

check_diff_report() {
  local expected
  expected=$(printf 'differs: development/axon.env\nonly on disk: production/extra.env\nonly in archive: qa/postgres.env')
  t_eq 3 "$RC" "$HALF differences exit"
  t_eq "$expected" "$(cat "$OUT")" "$HALF differences output"
}

check_sees_dotfiles() {
  t_sandbox
  init_and_pack
  each_half add_dotfile
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault check
  each_half check_dotfile
}

add_dotfile() {
  printf 'x\n' > "$SB/!ref/vault/development/.note"
}

check_dotfile() {
  t_eq 3 "$RC" "$HALF dotfile exit"
  t_eq "only on disk: development/.note" "$(cat "$OUT")" "$HALF dotfile output"
}

check_wrong_password() {
  t_sandbox
  init_and_pack
  printf -v TWIN_STDIN '%s\n' "wrong"
  twin_continue vault check
  each_half check_check_wrong_password

  t_sandbox
  twin vault check
  each_half check_check_no_archive
}

check_check_wrong_password() {
  t_eq 1 "$RC" "$HALF check wrong-password exit"
  t_match "wrong password or damaged archive" "$(cat "$ERR")" "$HALF check wrong-password error"
  t_no_file "$SB/!tmp/vault-work"
}

check_check_no_archive() {
  t_eq 1 "$RC" "$HALF check no archive exit"
  t_match "no archive at !ref/vault\.7z" "$(cat "$ERR")" "$HALF check no archive error"
}

unpack_into_empty() {
  t_sandbox
  init_and_pack
  each_half remove_vault_dir
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault unpack
  each_half check_unpack_into_empty
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault check
  each_half check_matches
}

check_unpack_into_empty() {
  t_eq 0 "$RC" "$HALF unpack exit"
  t_match 'unpacked 7 files into !ref/vault/' "$(cat "$OUT")" "$HALF unpack message"
  t_file "$SB/!ref/vault/development/postgres.env"
  t_file "$SB/!ref/vault/qa/axon.env"
  t_file "$SB/!ref/vault/production/axon.env"
  t_no_file "$SB/!tmp/vault-work"
}

unpack_local_changes() {
  printf '# edited\n' >> "$SB/!ref/vault/development/axon.env"
  printf 'X=1\n' > "$SB/!ref/vault/development/extra.env"
}

save_local_shas() {
  file_sha "$SB/!ref/vault/development/axon.env" > "$T_TMP/local-axon-$HALF"
  file_sha "$SB/!ref/vault/development/extra.env" > "$T_TMP/local-extra-$HALF"
}

unpack_refuses_local_changes() {
  t_sandbox
  init_and_pack
  each_half unpack_local_changes
  each_half save_local_shas
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault unpack
  each_half check_unpack_refused
}

check_unpack_refused() {
  local out
  out=$(cat "$OUT")
  t_eq 1 "$RC" "$HALF unpack refused exit"
  t_match 'differs: development/axon\.env' "$out" "$HALF unpack names changed file"
  t_match 'only on disk: development/extra\.env' "$out" "$HALF unpack names added file"
  t_match "refusing to overwrite" "$(cat "$ERR")" "$HALF unpack refused error"
  t_eq "$(cat "$T_TMP/local-axon-$HALF")" "$(file_sha "$SB/!ref/vault/development/axon.env")" "$HALF changed file untouched"
  t_eq "$(cat "$T_TMP/local-extra-$HALF")" "$(file_sha "$SB/!ref/vault/development/extra.env")" "$HALF added file untouched"
  t_no_file "$SB/!tmp/vault-work"
}

unpack_force() {
  t_sandbox
  init_and_pack
  each_half unpack_local_changes
  each_half add_notes_outside
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault unpack --force
  each_half check_unpack_force
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault check
  each_half check_matches
}

add_notes_outside() {
  printf 'keep notes\n' > "$SB/!ref/vault/notes.txt"
}

check_unpack_force() {
  t_eq 0 "$RC" "$HALF unpack force exit"
  t_match 'unpacked 7 files into !ref/vault/' "$(cat "$OUT")" "$HALF unpack force message"
  t_no_file "$SB/!ref/vault/development/extra.env"
  t_eq "keep notes" "$(cat "$SB/!ref/vault/notes.txt")" "$HALF notes.txt unchanged"
  t_no_file "$SB/!tmp/vault-work"
}

add_nested_subdir() {
  mkdir -p "$SB/!ref/vault/development/sub"
  printf 'NESTED=1\n' > "$SB/!ref/vault/development/sub/nested.env"
}

unpack_permissions() {
  if is_windows_host; then
    return
  fi
  t_sandbox
  twin vault init
  each_half add_nested_subdir
  printf -v TWIN_STDIN '%s\n' "$PW" "$PW"
  twin_continue vault pack
  each_half remove_vault_dir
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault unpack
  each_half check_unpack_permissions
}

check_unpack_permissions() {
  local env file
  t_eq 0 "$RC" "$HALF unpack permissions exit"
  t_eq 700 "$(file_mode "$SB/!ref/vault")" "$HALF !ref/vault folder mode"
  t_eq 600 "$(file_mode "$SB/!ref/vault.7z")" "$HALF archive mode"
  for env in development qa production; do
    t_eq 700 "$(file_mode "$SB/!ref/vault/$env")" "$HALF $env folder mode"
    file=$SB/!ref/vault/$env/postgres.env
    t_eq 600 "$(file_mode "$file")" "$HALF $env/postgres.env mode"
    file=$SB/!ref/vault/$env/axon.env
    t_eq 600 "$(file_mode "$file")" "$HALF $env/axon.env mode"
  done
  t_eq 600 "$(file_mode "$SB/!ref/vault/development/zitadel.env")" "$HALF development/zitadel.env mode"
  t_eq 700 "$(file_mode "$SB/!ref/vault/development/sub")" "$HALF development/sub folder mode"
  t_eq 600 "$(file_mode "$SB/!ref/vault/development/sub/nested.env")" "$HALF development/sub/nested.env mode"
}

stale_scratch_is_removed() {
  t_sandbox
  init_and_pack
  each_half seed_stale_scratch
  printf -v TWIN_STDIN '%s\n' "wrong"
  twin_continue vault check
  each_half check_stale_removed
}

seed_stale_scratch() {
  mkdir -p "$SB/!tmp/vault-work"
  printf 'stale\n' > "$SB/!tmp/vault-work/stale.env"
}

check_stale_removed() {
  t_eq 1 "$RC" "$HALF stale scratch exit"
  t_match "wrong password or damaged archive" "$(cat "$ERR")" "$HALF stale scratch error"
  t_no_file "$SB/!tmp/vault-work"
}

empty_archive_comparison() {
  t_sandbox
  mkdir -p "$SEED/!ref/vault/development"
  printf -v TWIN_STDIN '%s\n' "$PW" "$PW"
  twin vault pack
  each_half check_empty_archive_packed
  twin_continue vault init development
  each_half check_empty_archive_init
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault check
  each_half check_empty_archive_check
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault unpack
  each_half check_empty_archive_unpack_refused
}

check_empty_archive_packed() {
  t_eq 0 "$RC" "$HALF empty archive pack exit"
  t_match 'packed 0 files into !ref/vault\.7z' "$(cat "$OUT")" "$HALF empty archive packed message"
  t_file "$SB/!ref/vault.7z"
}

check_empty_archive_init() {
  t_eq 0 "$RC" "$HALF empty archive init exit"
  t_file "$SB/!ref/vault/development/axon.env"
}

check_empty_archive_check() {
  local expected
  expected=$(printf 'only on disk: development/axon.env\nonly on disk: development/postgres.env\nonly on disk: development/zitadel.env')
  t_eq 3 "$RC" "$HALF empty archive check exit"
  t_eq "$expected" "$(cat "$OUT")" "$HALF empty archive check output"
  t_not_contains "only in archive" "$(cat "$OUT")" "$HALF empty archive check has no archive-only files"
}

check_empty_archive_unpack_refused() {
  t_eq 1 "$RC" "$HALF empty archive unpack exit"
  t_match "refusing to overwrite" "$(cat "$ERR")" "$HALF empty archive unpack error"
  t_file "$SB/!ref/vault/development/axon.env"
  t_file "$SB/!ref/vault/development/postgres.env"
  t_file "$SB/!ref/vault/development/zitadel.env"
}

bracket_and_space_in_repo_path() {
  TWIN_SANDBOX_TAG='repo [with] space'
  t_sandbox
  twin vault init
  each_half check_bracket_init
  printf -v TWIN_STDIN '%s\n' "$PW" "$PW"
  twin_continue vault pack
  each_half check_bracket_pack
  printf -v TWIN_STDIN '%s\n' "$PW"
  twin_continue vault check
  each_half check_bracket_check
}

check_bracket_init() {
  t_eq 0 "$RC" "$HALF bracket init exit"
  t_file "$SB/!ref/vault/development/axon.env"
}

check_bracket_pack() {
  t_eq 0 "$RC" "$HALF bracket pack exit"
  t_eq "packed 7 files into !ref/vault.7z" "$(cat "$OUT")" "$HALF bracket pack message"
}

check_bracket_check() {
  t_eq 0 "$RC" "$HALF bracket check exit"
  t_eq "the vault matches !ref/vault.7z" "$(cat "$OUT")" "$HALF bracket check output"
}

t_case pack_first_archive pack_first_archive
t_case pack_password_with_spaces pack_password_with_spaces
t_case pack_first_mismatch pack_first_mismatch
t_case pack_without_input_fails pack_without_input_fails
t_case pack_refuses_non_ascii pack_refuses_non_ascii
t_case pack_nothing pack_nothing
t_case pack_only_development pack_only_development
t_case pack_wrong_password_keeps_archive pack_wrong_password_keeps_archive
t_case repack_then_check repack_then_check
t_case pack_refuses_files_only_in_archive pack_refuses_files_only_in_archive
t_case pack_force_drops_them pack_force_drops_them
t_case init_then_pack_after_clone init_then_pack_after_clone
t_case new_password new_password
t_case new_password_mismatch new_password_mismatch
t_case check_reports_differences check_reports_differences
t_case check_sees_dotfiles check_sees_dotfiles
t_case check_wrong_password check_wrong_password
t_case unpack_into_empty unpack_into_empty
t_case unpack_refuses_local_changes unpack_refuses_local_changes
t_case unpack_force unpack_force
t_case unpack_permissions unpack_permissions
t_case stale_scratch_is_removed stale_scratch_is_removed
t_case empty_archive_comparison empty_archive_comparison
t_case bracket_and_space_in_repo_path bracket_and_space_in_repo_path
t_done
