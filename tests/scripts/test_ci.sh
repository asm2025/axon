#!/usr/bin/env bash
# Tests for scripts/ci/*.sh against fakes, and static checks of GitHub workflows.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

git_commit_in() {
  local dir=$1 msg=$2
  (
    cd "$dir" || exit 1
    git -c core.autocrlf=false add -A
    git -c user.name=axon-test -c user.email=axon-test@example.com -c commit.gpgsign=false commit -q -m "$msg"
  )
}

git_tag_in() {
  local dir=$1 tag=$2
  (
    cd "$dir" || exit 1
    git tag "$tag"
  )
}

file_url() {
  local p
  p=$(canon_path "$1") || return 1
  printf 'file://%s' "$p"
}

make_ci_repo() {
  local dir=$1
  mkdir -p "$dir/scripts" "$dir/backend"
  if [ -d "$REPO/scripts/ci" ]; then
    cp -R "$REPO/scripts/ci" "$dir/scripts/ci"
  else
    mkdir -p "$dir/scripts/ci"
  fi
  ( cd "$dir" && git init -q )
}

make_oasdiff_bin() {
  local dir=$1
  twin_fake "$dir" oasdiff
}

make_oasdiff_spy() {
  local path=$1
  {
    printf '#!%s\n' "$TWIN_BASH_BIN"
    printf '%s\n' 'cat "$6"'
  } > "$path"
  chmod +x "$path"
}

clippy_passes_through() {
  local d log out err rc
  d="$T_TMP/clippy-pass"
  log="$T_TMP/clippy-pass.log"
  out="$T_TMP/clippy-pass.out"
  err="$T_TMP/clippy-pass.err"
  mkdir -p "$d"
  : > "$log"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$REPO/tests/scripts/fakes:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$REPO/scripts/ci/clippy.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 0 "$rc" "clippy exit"
  t_eq "$(printf 'cargo\tclippy\t--workspace\t--all-targets\t--all-features\t--\t-D\twarnings')" \
    "$(cat "$log")" "clippy command log"
}

clippy_failure_is_kept() {
  local d log out err rc
  d="$T_TMP/clippy-fail"
  log="$T_TMP/clippy-fail.log"
  out="$T_TMP/clippy-fail.out"
  err="$T_TMP/clippy-fail.err"
  mkdir -p "$d"
  : > "$log"
  printf '101' > "$d/cargo.clippy.exit"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$REPO/tests/scripts/fakes:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$REPO/scripts/ci/clippy.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 1 "$rc" "clippy failure exit"
  t_match '^error: ' "$(cat "$err")" "clippy failure stderr"
}

clippy_unresolved_path_fails() {
  local d log out err rc
  d="$T_TMP/clippy-unresolved"
  log="$T_TMP/clippy-unresolved.log"
  out="$T_TMP/clippy-unresolved.out"
  err="$T_TMP/clippy-unresolved.err"
  mkdir -p "$d"
  : > "$log"
  printf 'warning: `a::b` does not refer to a reachable function\n' > "$d/cargo.clippy.stderr"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$REPO/tests/scripts/fakes:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$REPO/scripts/ci/clippy.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 1 "$rc" "unresolved path exit"
  t_match '^error: .*backend/clippy\.toml' "$(cat "$err")" "unresolved path names backend/clippy.toml"
}

testkit_absent_passes() {
  local d log out err rc expected
  d="$T_TMP/testkit-absent"
  log="$T_TMP/testkit-absent.log"
  out="$T_TMP/testkit-absent.out"
  err="$T_TMP/testkit-absent.err"
  mkdir -p "$d"
  : > "$log"
  printf 'axon v0.1.0\n' > "$d/cargo.tree.stdout"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$REPO/tests/scripts/fakes:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$REPO/scripts/ci/testkit-free.sh"
  ) > "$out" 2> "$err" || rc=$?

  expected=$(printf 'cargo\ttree\t-e\tnormal,build,features\t-p\taxon\t--no-default-features\t--features\tserver\ncargo\ttree\t-e\tnormal,build,features\t-p\taxon\t--no-default-features\t--features\tcli')
  t_eq 0 "$rc" "testkit absent exit"
  t_eq "$expected" "$(cat "$log")" "testkit cargo tree calls"
}

testkit_present_fails() {
  local d state log out err rc
  d="$T_TMP/testkit-present"
  state="$T_TMP/testkit-present.state"
  log="$T_TMP/testkit-present.log"
  out="$T_TMP/testkit-present.out"
  err="$T_TMP/testkit-present.err"
  mkdir -p "$d" "$state"
  : > "$log"
  printf 'axon v0.1.0\n' > "$d/cargo.tree.1.stdout"
  printf 'axon-api feature "testkit"\n' > "$d/cargo.tree.2.stdout"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$REPO/tests/scripts/fakes:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_STATE="$state" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$REPO/scripts/ci/testkit-free.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 1 "$rc" "testkit present exit"
  t_match '^error: .*cli' "$(cat "$err")" "testkit present names cli"
}

# The real server tree is over 200 KB, more than a pipe holds.
testkit_early_in_a_large_tree_fails() {
  local d log out err rc
  d="$T_TMP/testkit-large"
  log="$T_TMP/testkit-large.log"
  out="$T_TMP/testkit-large.out"
  err="$T_TMP/testkit-large.err"
  mkdir -p "$d"
  : > "$log"
  awk 'BEGIN {
    print "axon-api feature \"testkit\""
    for (i = 0; i < 6000; i++) print "|   |-- some-dependency feature \"default\" (*)"
  }' > "$d/cargo.tree.stdout"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$REPO/tests/scripts/fakes:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$REPO/scripts/ci/testkit-free.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 1 "$rc" "testkit early in a large tree exit"
  t_match '^error: .*server' "$(cat "$err")" "testkit early in a large tree names server"
}

testkit_tree_failure_fails() {
  local d log out err rc
  d="$T_TMP/testkit-fail"
  log="$T_TMP/testkit-fail.log"
  out="$T_TMP/testkit-fail.out"
  err="$T_TMP/testkit-fail.err"
  mkdir -p "$d"
  : > "$log"
  printf '101' > "$d/cargo.tree.exit"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$REPO/tests/scripts/fakes:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$REPO/scripts/ci/testkit-free.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 1 "$rc" "testkit tree failure exit"
  t_match '^error: ' "$(cat "$err")" "testkit tree failure stderr"
}

testkit_empty_tree_fails() {
  local d log out err rc
  d="$T_TMP/testkit-empty"
  log="$T_TMP/testkit-empty.log"
  out="$T_TMP/testkit-empty.out"
  err="$T_TMP/testkit-empty.err"
  mkdir -p "$d"
  : > "$log"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$REPO/tests/scripts/fakes:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$REPO/scripts/ci/testkit-free.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 1 "$rc" "testkit empty tree exit"
  t_match '^error: ' "$(cat "$err")" "testkit empty tree stderr"
}

openapi_no_tag_is_a_notice() {
  local repo bin d log out err rc
  repo="$T_TMP/openapi-notag"
  bin="$T_TMP/openapi-notag.bin"
  d="$T_TMP/openapi-notag.dir"
  log="$T_TMP/openapi-notag.log"
  out="$T_TMP/openapi-notag.out"
  err="$T_TMP/openapi-notag.err"
  mkdir -p "$d"
  : > "$log"
  make_oasdiff_bin "$bin"
  make_ci_repo "$repo"
  printf '{"openapi":"3.1.0","info":{"title":"axon","version":"0.1.0"}}\n' > "$repo/backend/openapi.json"
  git_commit_in "$repo" "initial"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$bin:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$repo/scripts/ci/openapi-breaking.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 0 "$rc" "no tag exit"
  t_match '^::notice::' "$(cat "$out")" "no tag prints notice"
  t_eq "" "$(cat "$log")" "oasdiff not called when no tag"
}

openapi_shallow_clone_fails() {
  local origin clone bin d log out err rc
  origin="$T_TMP/openapi-shallow-origin"
  clone="$T_TMP/openapi-shallow-clone"
  bin="$T_TMP/openapi-shallow.bin"
  d="$T_TMP/openapi-shallow.dir"
  log="$T_TMP/openapi-shallow.log"
  out="$T_TMP/openapi-shallow.out"
  err="$T_TMP/openapi-shallow.err"
  mkdir -p "$d"
  : > "$log"
  make_oasdiff_bin "$bin"
  make_ci_repo "$origin"
  printf '{"version":"v1"}\n' > "$origin/backend/openapi.json"
  git_commit_in "$origin" "v1"
  git_tag_in "$origin" v1.0.0
  printf '{"version":"v2"}\n' > "$origin/backend/openapi.json"
  git_commit_in "$origin" "v2"
  ( cd "$T_TMP" && git clone -q --depth 1 "$(file_url "$origin")" openapi-shallow-clone )

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$bin:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$clone/scripts/ci/openapi-breaking.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 1 "$rc" "shallow clone exit"
  t_match '^error: .*fetch-depth: 0' "$(cat "$err")" "shallow clone names fetch-depth: 0"
}

openapi_picks_the_newest_tag() {
  local repo bin spy log out err rc
  repo="$T_TMP/openapi-newest"
  bin="$T_TMP/openapi-newest.bin"
  spy="$T_TMP/openapi-newest-spy.sh"
  log="$T_TMP/openapi-newest.log"
  out="$T_TMP/openapi-newest.out"
  err="$T_TMP/openapi-newest.err"
  : > "$log"
  make_oasdiff_bin "$bin"
  make_oasdiff_spy "$spy"
  make_ci_repo "$repo"

  local t
  for t in v1.0.0-rc.1 v1.0.0 v1.9.0 v1.10.0; do
    printf '{"tag":"%s"}\n' "$t" > "$repo/backend/openapi.json"
    git_commit_in "$repo" "$t"
    git_tag_in "$repo" "$t"
  done
  printf '{"tag":"head"}\n' > "$repo/backend/openapi.json"
  git_commit_in "$repo" "head"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$bin:$PATH" AXON_FAKE_REAL_OASDIFF="$spy" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$repo/scripts/ci/openapi-breaking.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 0 "$rc" "newest tag exit"
  t_eq '{"tag":"v1.10.0"}' "$(cat "$out")" "newest tag base document"
}

openapi_release_beats_its_candidate() {
  local repo bin spy log out err rc
  repo="$T_TMP/openapi-rc"
  bin="$T_TMP/openapi-rc.bin"
  spy="$T_TMP/openapi-rc-spy.sh"
  log="$T_TMP/openapi-rc.log"
  out="$T_TMP/openapi-rc.out"
  err="$T_TMP/openapi-rc.err"
  : > "$log"
  make_oasdiff_bin "$bin"
  make_oasdiff_spy "$spy"
  make_ci_repo "$repo"

  printf '{"tag":"v1.0.0-rc.1"}\n' > "$repo/backend/openapi.json"
  git_commit_in "$repo" "rc"
  git_tag_in "$repo" v1.0.0-rc.1
  printf '{"tag":"v1.0.0"}\n' > "$repo/backend/openapi.json"
  git_commit_in "$repo" "release"
  git_tag_in "$repo" v1.0.0

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$bin:$PATH" AXON_FAKE_REAL_OASDIFF="$spy" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$repo/scripts/ci/openapi-breaking.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 0 "$rc" "release vs rc exit"
  t_eq '{"tag":"v1.0.0"}' "$(cat "$out")" "release beats its candidate"
}

openapi_breaking_fails() {
  local repo bin d log out err rc
  repo="$T_TMP/openapi-breaking"
  bin="$T_TMP/openapi-breaking.bin"
  d="$T_TMP/openapi-breaking.dir"
  log="$T_TMP/openapi-breaking.log"
  out="$T_TMP/openapi-breaking.out"
  err="$T_TMP/openapi-breaking.err"
  mkdir -p "$d"
  : > "$log"
  printf '1' > "$d/oasdiff.breaking.exit"
  make_oasdiff_bin "$bin"
  make_ci_repo "$repo"
  printf '{"tag":"v1.0.0"}\n' > "$repo/backend/openapi.json"
  git_commit_in "$repo" "v1"
  git_tag_in "$repo" v1.0.0

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$bin:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$repo/scripts/ci/openapi-breaking.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 1 "$rc" "breaking exit"
  t_match '^error: ' "$(cat "$err")" "breaking stderr"
}

# oasdiff rates a removed request parameter or property as a warning, and any
# removal after a deprecation as information.
openapi_removals_are_breaking() {
  local repo bin d log rc id levels
  repo="$T_TMP/openapi-removals"
  bin="$T_TMP/openapi-removals.bin"
  d="$T_TMP/openapi-removals.dir"
  log="$T_TMP/openapi-removals.log"
  mkdir -p "$d"
  : > "$log"
  make_oasdiff_bin "$bin"
  make_ci_repo "$repo"
  printf '{"tag":"v1.0.0"}\n' > "$repo/backend/openapi.json"
  git_commit_in "$repo" "v1"
  git_tag_in "$repo" v1.0.0

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$bin:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$repo/scripts/ci/openapi-breaking.sh"
  ) > /dev/null 2>&1 || rc=$?

  t_eq 0 "$rc" "removals exit"
  t_match "$(printf '^oasdiff\tbreaking\t--fail-on\tWARN\t--severity-levels\t')" "$(cat "$log")" "oasdiff fails on warnings"
  levels=$(cat "$REPO/scripts/ci/oasdiff-levels.txt")
  for id in api-removed api-path-removed request-parameter-removed request-property-removed response-required-property-removed; do
    t_match "^$id-with-deprecation err\$" "$levels" "$id after a deprecation is an error"
  done
}

openapi_tag_without_a_document_fails() {
  local repo bin d log out err rc
  repo="$T_TMP/openapi-nodoc"
  bin="$T_TMP/openapi-nodoc.bin"
  d="$T_TMP/openapi-nodoc.dir"
  log="$T_TMP/openapi-nodoc.log"
  out="$T_TMP/openapi-nodoc.out"
  err="$T_TMP/openapi-nodoc.err"
  mkdir -p "$d"
  : > "$log"
  make_oasdiff_bin "$bin"
  make_ci_repo "$repo"
  printf 'hello\n' > "$repo/README.md"
  git_commit_in "$repo" "no doc"
  git_tag_in "$repo" v1.0.0
  printf '{"tag":"head"}\n' > "$repo/backend/openapi.json"
  git_commit_in "$repo" "add doc"

  rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$bin:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$repo/scripts/ci/openapi-breaking.sh"
  ) > "$out" 2> "$err" || rc=$?

  t_eq 1 "$rc" "tag without document exit"
  t_match '^error: .*v1\.0\.0' "$(cat "$err")" "tag without document names tag"
}

actions_are_pinned() {
  local wf lines line count=0
  for wf in "$REPO"/.github/workflows/*.yml; do
    [ -e "$wf" ] || continue
    count=$((count + 1))
    lines=$(grep -En '^[[:space:]]*-?[[:space:]]*uses:' "$wf" || true)
    t_true "$(basename "$wf") has uses: lines" test -n "$lines"
    while IFS= read -r line; do
      [ -n "$line" ] || continue
      t_match '@[0-9a-f]{40} # v[0-9]' "$line" "$(basename "$wf") pinned action: $line"
    done <<EOF_USES
$lines
EOF_USES
  done
  t_true "found at least one workflow file" test "$count" -gt 0
}

ci_runners_are_exact() {
  local wf="$REPO/.github/workflows/ci.yml"
  t_file "$wf"
  [ -f "$wf" ] || return 0
  t_match 'runs-on:' "$(cat "$wf")" "ci.yml defines runs-on"
  t_not_contains '-latest' "$(cat "$wf")" "ci.yml uses exact runner labels"
}

ci_cancels_only_pull_requests() {
  local wf="$REPO/.github/workflows/ci.yml"
  t_file "$wf"
  [ -f "$wf" ] || return 0
  # A run id is unique, so a push shares its group with no other run.
  t_match '^  group: ci-\$\{\{ github\.event\.pull_request\.number \|\| github\.run_id \}\}$' "$(grep -E '^  group:' "$wf" || true)" "ci.yml concurrency group"
}

ci_tests_the_server_alone() {
  local wf="$REPO/.github/workflows/ci.yml" server_lines ws_lines line plain=0 all=0
  t_file "$wf"
  [ -f "$wf" ] || return 0
  server_lines=$(grep -En 'cargo test.*-p axon-server' "$wf" || true)
  t_true "ci.yml runs cargo test -p axon-server" test -n "$server_lines"
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    t_match ':[[:space:]]*(run:[[:space:]]*)?cargo test -p axon-server([[:space:]]+--all-features)?[[:space:]]*$' "$line" "axon-server runs alone: $line"
    case "$line" in
      *--all-features*) all=$((all + 1)) ;;
      *) plain=$((plain + 1)) ;;
    esac
  done <<EOF_SERVER
$server_lines
EOF_SERVER
  t_true "ci.yml runs cargo test -p axon-server without features" test "$plain" -ge 1
  t_true "ci.yml runs cargo test -p axon-server --all-features" test "$all" -ge 1
  ws_lines=$(grep -En 'cargo test.*--workspace' "$wf" || true)
  t_true "ci.yml runs cargo test --workspace" test -n "$ws_lines"
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    t_match '--exclude axon-server' "$line" "workspace test excludes axon-server: $line"
  done <<EOF_WS
$ws_lines
EOF_WS
}

make_toolchain_repo() {
  local dir=$1
  make_ci_repo "$dir"
  mkdir -p "$dir/app/rust"
  printf '[toolchain]\nchannel = "1.100.1"\n' > "$dir/backend/rust-toolchain.toml"
  printf '[toolchain]\nchannel = "1.100.1"\n' > "$dir/app/rust/rust-toolchain.toml"
}

run_toolchain_sync() {
  local repo=$1 out=$2 err=$3 rc=0
  (
    cd "$T_TMP/cwd"
    "$TWIN_BASH_BIN" "$repo/scripts/ci/rust-toolchain-sync.sh"
  ) > "$out" 2> "$err" || rc=$?
  printf '%s' "$rc"
}

toolchain_sync_matches_passes() {
  local repo out err rc
  repo="$T_TMP/toolchain-match"
  out="$T_TMP/toolchain-match.out"
  err="$T_TMP/toolchain-match.err"
  make_toolchain_repo "$repo"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 0 "$rc" "matching toolchains exit"
  t_eq "" "$(cat "$err")" "matching toolchains stderr"
}

toolchain_sync_handles_crlf_and_comments() {
  local repo out err rc
  repo="$T_TMP/toolchain-crlf"
  out="$T_TMP/toolchain-crlf.out"
  err="$T_TMP/toolchain-crlf.err"
  make_toolchain_repo "$repo"
  printf '[toolchain]\nchannel = "1.100.1" # pin\n' > "$repo/backend/rust-toolchain.toml"
  printf '[toolchain]\r\nchannel   =   "1.100.1"\r\nprofile = "minimal"\r\n' > "$repo/app/rust/rust-toolchain.toml"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 0 "$rc" "CRLF and comments exit"
  t_eq "" "$(cat "$err")" "CRLF and comments stderr"

  repo="$T_TMP/toolchain-single-quotes"
  out="$T_TMP/toolchain-single-quotes.out"
  err="$T_TMP/toolchain-single-quotes.err"
  make_toolchain_repo "$repo"
  printf "[toolchain]\nchannel = '1.100.1'\n" > "$repo/backend/rust-toolchain.toml"
  printf "[toolchain]\nchannel = '1.100.1'\n" > "$repo/app/rust/rust-toolchain.toml"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 0 "$rc" "single-quoted channel exit"
  t_eq "" "$(cat "$err")" "single-quoted channel stderr"

  repo="$T_TMP/toolchain-other-section"
  out="$T_TMP/toolchain-other-section.out"
  err="$T_TMP/toolchain-other-section.err"
  make_toolchain_repo "$repo"
  printf '[other]\nchannel = "9.9.9"\n[toolchain]\nchannel = "1.100.1"\n' > "$repo/backend/rust-toolchain.toml"
  printf '[toolchain]\nchannel = "1.100.1"\n[other]\nchannel = "9.9.9"\n' > "$repo/app/rust/rust-toolchain.toml"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 0 "$rc" "other section channel ignored exit"
  t_eq "" "$(cat "$err")" "other section channel ignored stderr"
}

toolchain_sync_fails_on_mismatch() {
  local repo out err rc
  repo="$T_TMP/toolchain-mismatch"
  out="$T_TMP/toolchain-mismatch.out"
  err="$T_TMP/toolchain-mismatch.err"
  make_toolchain_repo "$repo"
  printf '[toolchain]\nchannel = "1.99.0"\n' > "$repo/app/rust/rust-toolchain.toml"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 1 "$rc" "mismatched toolchains exit"
  t_match '^error: app/rust/rust-toolchain\.toml pins 1\.99\.0, but backend/rust-toolchain\.toml pins 1\.100\.1$' \
    "$(cat "$err")" "mismatch names both files and versions"
}

toolchain_sync_rejects_missing_or_empty_channel() {
  local repo out err rc
  repo="$T_TMP/toolchain-missing-file"
  out="$T_TMP/toolchain-missing-file.out"
  err="$T_TMP/toolchain-missing-file.err"
  make_toolchain_repo "$repo"
  rm "$repo/app/rust/rust-toolchain.toml"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 1 "$rc" "missing toolchain file exit"
  t_match '^error: ' "$(cat "$err")" "missing toolchain file stderr"

  repo="$T_TMP/toolchain-empty-channel"
  out="$T_TMP/toolchain-empty-channel.out"
  err="$T_TMP/toolchain-empty-channel.err"
  make_toolchain_repo "$repo"
  printf '[toolchain]\nchannel = ""\n' > "$repo/app/rust/rust-toolchain.toml"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 1 "$rc" "empty channel exit"
  t_match '^error: ' "$(cat "$err")" "empty channel stderr"

  repo="$T_TMP/toolchain-no-channel"
  out="$T_TMP/toolchain-no-channel.out"
  err="$T_TMP/toolchain-no-channel.err"
  make_toolchain_repo "$repo"
  printf '[toolchain]\nprofile = "minimal"\n' > "$repo/app/rust/rust-toolchain.toml"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 1 "$rc" "missing channel exit"
  t_match '^error: ' "$(cat "$err")" "missing channel stderr"

  repo="$T_TMP/toolchain-duplicate-channel"
  out="$T_TMP/toolchain-duplicate-channel.out"
  err="$T_TMP/toolchain-duplicate-channel.err"
  make_toolchain_repo "$repo"
  printf '[toolchain]\nchannel = "1.100.1"\nchannel = "1.100.1"\n' > "$repo/app/rust/rust-toolchain.toml"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 1 "$rc" "duplicate channel exit"
  t_match '^error: ' "$(cat "$err")" "duplicate channel stderr"

  repo="$T_TMP/toolchain-other-section-only"
  out="$T_TMP/toolchain-other-section-only.out"
  err="$T_TMP/toolchain-other-section-only.err"
  make_toolchain_repo "$repo"
  printf '[other]\nchannel = "1.100.1"\n[toolchain]\nprofile = "minimal"\n' > "$repo/app/rust/rust-toolchain.toml"
  rc=$(run_toolchain_sync "$repo" "$out" "$err")
  t_eq 1 "$rc" "channel only under other section exit"
  t_match '^error: ' "$(cat "$err")" "channel only under other section stderr"
}

run_bridge_clippy() {
  local d=$1 state=$2 log=$3 out=$4 err=$5 rc=0
  (
    cd "$T_TMP/cwd"
    PATH="$REPO/tests/scripts/fakes:$PATH" AXON_FAKE_DIR="$d" AXON_FAKE_STATE="$state" AXON_FAKE_LOG="$log" \
      "$TWIN_BASH_BIN" "$REPO/scripts/ci/bridge-clippy.sh"
  ) > "$out" 2> "$err" || rc=$?
  printf '%s' "$rc"
}

bridge_clippy_runs_both_passes() {
  local d state log out err rc expected
  d="$T_TMP/bridge-clippy-pass"
  state="$T_TMP/bridge-clippy-pass.state"
  log="$T_TMP/bridge-clippy-pass.log"
  out="$T_TMP/bridge-clippy-pass.out"
  err="$T_TMP/bridge-clippy-pass.err"
  mkdir -p "$d" "$state"
  : > "$log"
  rc=$(run_bridge_clippy "$d" "$state" "$log" "$out" "$err")
  t_eq 0 "$rc" "bridge clippy exit"
  expected=$(printf 'cargo\tclippy\t--all-targets\t--all-features\t--\t-D\twarnings\ncargo\tclippy\t--lib\t--\t-D\twarnings')
  t_eq "$expected" "$(cat "$log")" "bridge clippy command log"
}

bridge_clippy_failure_is_kept() {
  local d state log out err rc
  d="$T_TMP/bridge-clippy-fail"
  state="$T_TMP/bridge-clippy-fail.state"
  log="$T_TMP/bridge-clippy-fail.log"
  out="$T_TMP/bridge-clippy-fail.out"
  err="$T_TMP/bridge-clippy-fail.err"
  mkdir -p "$d" "$state"
  : > "$log"
  printf '101' > "$d/cargo.clippy.2.exit"
  rc=$(run_bridge_clippy "$d" "$state" "$log" "$out" "$err")
  t_eq 1 "$rc" "bridge clippy failure exit"
  t_match '^error: ' "$(cat "$err")" "bridge clippy failure stderr"
}

bridge_clippy_unresolved_path_fails() {
  local d state log out err rc
  d="$T_TMP/bridge-clippy-unresolved"
  state="$T_TMP/bridge-clippy-unresolved.state"
  log="$T_TMP/bridge-clippy-unresolved.log"
  out="$T_TMP/bridge-clippy-unresolved.out"
  err="$T_TMP/bridge-clippy-unresolved.err"
  mkdir -p "$d" "$state"
  : > "$log"
  printf 'warning: `a::b` does not refer to a reachable function\n' > "$d/cargo.clippy.2.stderr"
  rc=$(run_bridge_clippy "$d" "$state" "$log" "$out" "$err")
  t_eq 1 "$rc" "bridge unresolved path exit"
  t_match '^error: .*app/rust/clippy\.toml' "$(cat "$err")" "bridge unresolved path names app/rust/clippy.toml"
}

make_android_sdk() {
  local home=$1
  mkdir -p "$home/build-tools/37.0.0" "$home/cmdline-tools/latest/bin"
  cat > "$home/build-tools/37.0.0/aapt2" <<'EOF_AAPT2'
#!/usr/bin/env bash
case "$2" in
  xmltree)
    case "$4" in
      AndroidManifest.xml) cat "$AXON_FAKE_ANDROID_DIR/aapt2.manifest" ;;
      *) cat "$AXON_FAKE_ANDROID_DIR/$4" ;;
    esac
    ;;
  resources) cat "$AXON_FAKE_ANDROID_DIR/aapt2.resources" ;;
esac
EOF_AAPT2
  cat > "$home/cmdline-tools/latest/bin/apkanalyzer" <<'EOF_APKANALYZER'
#!/usr/bin/env bash
cat "$AXON_FAKE_ANDROID_DIR/apkanalyzer.dex"
EOF_APKANALYZER
  chmod +x "$home/build-tools/37.0.0/aapt2" "$home/cmdline-tools/latest/bin/apkanalyzer"
}

# Mirrors real aapt2 output for a release APK that keeps the TLS verifier AAR's network config, whose
# file resource shrinking renames.
default_android_outputs() {
  local cfg=$1
  mkdir -p "$cfg/res"
  {
    printf 'E: manifest (line=2)\n    E: application (line=30)\n'
    printf '      A: http://schemas.android.com/apk/res/android:networkSecurityConfig(0x01010527)=@0x7f100001\n'
  } > "$cfg/aapt2.manifest"
  {
    printf '  type style id=0e entryCount=1\n    resource 0x7f0e00db style/LaunchTheme\n      () (style) size=0\n'
    printf '  type xml id=10 entryCount=2\n    resource 0x7f100001 xml/network_security_config\n'
    printf '      () (file) res/8G.xml type=XML\n'
    printf '    resource 0x7f100002 xml/other\n      () (file) res/other.xml type=XML\n'
  } > "$cfg/aapt2.resources"
  {
    printf 'E: network-security-config (line=2)\n    E: base-config (line=3)\n'
    printf '      A: cleartextTrafficPermitted=false\n    E: domain-config (line=9)\n'
    printf '      A: cleartextTrafficPermitted=true\n        E: domain (line=10)\n'
    printf '          A: includeSubdomains=true\n            T: "e5.c.lencr.org"\n'
  } > "$cfg/res/8G.xml"
  printf 'org.rustls.platformverifier.CertificateVerifier\nio.github.asm2025.axon.AxonTlsInit\n' > "$cfg/apkanalyzer.dex"
}

# Print a compiled network config with one trust anchor, given the anchor's src value as aapt2 prints it.
network_config_with_anchor() {
  printf 'E: network-security-config (line=2)\n    E: base-config (line=3)\n'
  printf '        E: trust-anchors (line=4)\n            E: certificates (line=5)\n'
  printf '              A: src=%s\n' "$1"
}

run_android_release_check() {
  local home=$1 cfg=$2 apk=$3 out=$4 err=$5 rc=0
  shift 5
  (
    cd "$T_TMP/cwd"
    ANDROID_HOME="$home" AXON_FAKE_ANDROID_DIR="$cfg" \
      "$TWIN_BASH_BIN" "$REPO/app/tool/check-android-release.sh" "$@" "$apk"
  ) > "$out" 2> "$err" || rc=$?
  printf '%s' "$rc"
}

android_release_clean_apk_passes() {
  local home cfg apk out err rc
  home="$T_TMP/android-clean-sdk"
  cfg="$T_TMP/android-clean-cfg"
  apk="$T_TMP/android-clean.apk"
  out="$T_TMP/android-clean.out"
  err="$T_TMP/android-clean.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  : > "$apk"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 0 "$rc" "clean APK exit"
  t_match '^ok: ' "$(cat "$out")" "clean APK stdout"
}

android_release_extra_trust_anchor_fails() {
  local home cfg apk out err rc
  home="$T_TMP/android-anchor-sdk"
  cfg="$T_TMP/android-anchor-cfg"
  apk="$T_TMP/android-anchor.apk"
  out="$T_TMP/android-anchor.out"
  err="$T_TMP/android-anchor.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  : > "$apk"
  network_config_with_anchor '"user" (Raw: "user")' > "$cfg/res/8G.xml"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "user trust anchor exit"
  t_match '^error: .*trust anchor' "$(cat "$err")" "user trust anchor stderr"
  network_config_with_anchor '@0x7f0f0001' > "$cfg/res/8G.xml"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "bundled trust anchor exit"
  t_match '^error: .*trust anchor' "$(cat "$err")" "bundled trust anchor stderr"
  network_config_with_anchor '"system" (Raw: "system")' > "$cfg/res/8G.xml"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 0 "$rc" "system trust anchor exit"
}

android_release_every_config_variant_is_checked() {
  local home cfg apk out err rc
  home="$T_TMP/android-variant-sdk"
  cfg="$T_TMP/android-variant-cfg"
  apk="$T_TMP/android-variant.apk"
  out="$T_TMP/android-variant.out"
  err="$T_TMP/android-variant.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  : > "$apk"
  printf '%s\n' '  type xml id=10 entryCount=1' '    resource 0x7f100001 xml/network_security_config' \
    '      () (file) res/8G.xml type=XML' '      (v31) (file) res/9H.xml type=XML' > "$cfg/aapt2.resources"
  network_config_with_anchor '"user" (Raw: "user")' > "$cfg/res/9H.xml"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "second config variant exit"
  t_match '^error: .*trust anchor' "$(cat "$err")" "second config variant stderr"
}

android_release_debug_overrides_fails() {
  local home cfg apk out err rc
  home="$T_TMP/android-debugoverrides-sdk"
  cfg="$T_TMP/android-debugoverrides-cfg"
  apk="$T_TMP/android-debugoverrides.apk"
  out="$T_TMP/android-debugoverrides.out"
  err="$T_TMP/android-debugoverrides.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  : > "$apk"
  printf 'E: network-security-config (line=2)\n    E: debug-overrides (line=3)\n' > "$cfg/res/8G.xml"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "debug overrides exit"
  t_match '^error: .*debug-overrides' "$(cat "$err")" "debug overrides stderr"
}

android_release_missing_network_config_fails() {
  local home cfg apk out err rc
  home="$T_TMP/android-noconfig-sdk"
  cfg="$T_TMP/android-noconfig-cfg"
  apk="$T_TMP/android-noconfig.apk"
  out="$T_TMP/android-noconfig.out"
  err="$T_TMP/android-noconfig.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  : > "$apk"
  printf 'E: manifest (line=2)\n    E: application (line=30)\n' > "$cfg/aapt2.manifest"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "missing networkSecurityConfig exit"
  t_match '^error: .*networkSecurityConfig' "$(cat "$err")" "missing networkSecurityConfig stderr"
}

android_release_unreadable_network_config_fails() {
  local home cfg apk out err rc
  home="$T_TMP/android-unreadable-sdk"
  cfg="$T_TMP/android-unreadable-cfg"
  apk="$T_TMP/android-unreadable.apk"
  out="$T_TMP/android-unreadable.out"
  err="$T_TMP/android-unreadable.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  : > "$apk"
  printf '  type xml id=10 entryCount=0\n' > "$cfg/aapt2.resources"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "unresolved network config exit"
  t_match '^error: .*network config' "$(cat "$err")" "unresolved network config stderr"

  default_android_outputs "$cfg"
  : > "$cfg/res/8G.xml"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "empty network config exit"
  t_match '^error: .*empty' "$(cat "$err")" "empty network config stderr"
}

android_release_missing_verifier_class_fails() {
  local home cfg apk out err rc
  home="$T_TMP/android-verifier-sdk"
  cfg="$T_TMP/android-verifier-cfg"
  apk="$T_TMP/android-verifier.apk"
  out="$T_TMP/android-verifier.out"
  err="$T_TMP/android-verifier.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  printf 'io.github.asm2025.axon.AxonTlsInit\n' > "$cfg/apkanalyzer.dex"
  : > "$apk"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "missing verifier class exit"
  t_match '^error: .*CertificateVerifier' "$(cat "$err")" "missing verifier class named"
}

android_release_missing_tls_init_class_fails() {
  local home cfg apk out err rc
  home="$T_TMP/android-tlsinit-sdk"
  cfg="$T_TMP/android-tlsinit-cfg"
  apk="$T_TMP/android-tlsinit.apk"
  out="$T_TMP/android-tlsinit.out"
  err="$T_TMP/android-tlsinit.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  printf 'org.rustls.platformverifier.CertificateVerifier\n' > "$cfg/apkanalyzer.dex"
  : > "$apk"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "missing AxonTlsInit exit"
  t_match '^error: .*AxonTlsInit' "$(cat "$err")" "missing AxonTlsInit named"
}

android_release_allow_dev_trust_skips_config_but_keeps_dex_check() {
  local home cfg apk out err rc
  home="$T_TMP/android-devtrust-sdk"
  cfg="$T_TMP/android-devtrust-cfg"
  apk="$T_TMP/android-devtrust.apk"
  out="$T_TMP/android-devtrust.out"
  err="$T_TMP/android-devtrust.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  network_config_with_anchor '"user" (Raw: "user")' > "$cfg/res/8G.xml"
  : > "$apk"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err" --allow-dev-trust)
  t_eq 0 "$rc" "allow dev trust with dex classes exit"
  printf 'org.rustls.platformverifier.CertificateVerifier\n' > "$cfg/apkanalyzer.dex"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err" --allow-dev-trust)
  t_eq 1 "$rc" "allow dev trust still checks dex exit"
  t_match '^error: .*AxonTlsInit' "$(cat "$err")" "allow dev trust names AxonTlsInit"
}

android_release_empty_aapt2_output_fails() {
  local home cfg apk out err rc
  home="$T_TMP/android-empty-sdk"
  cfg="$T_TMP/android-empty-cfg"
  apk="$T_TMP/android-empty.apk"
  out="$T_TMP/android-empty.out"
  err="$T_TMP/android-empty.err"
  make_android_sdk "$home"
  default_android_outputs "$cfg"
  : > "$apk"
  : > "$cfg/aapt2.manifest"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "empty manifest exit"
  t_match '^error: .*empty' "$(cat "$err")" "empty manifest stderr"

  default_android_outputs "$cfg"
  : > "$cfg/aapt2.resources"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "empty resources exit"
  t_match '^error: .*empty' "$(cat "$err")" "empty resources stderr"

  default_android_outputs "$cfg"
  printf '  \n\t\n' > "$cfg/aapt2.manifest"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "whitespace manifest exit"
  t_match '^error: .*empty' "$(cat "$err")" "whitespace manifest stderr"

  default_android_outputs "$cfg"
  printf '  \n\t\n' > "$cfg/aapt2.resources"
  rc=$(run_android_release_check "$home" "$cfg" "$apk" "$out" "$err")
  t_eq 1 "$rc" "whitespace resources exit"
  t_match '^error: .*empty' "$(cat "$err")" "whitespace resources stderr"
}

shell_scripts_are_executable() {
  local listing line mode path bad=""
  listing=$(cd "$REPO" && git ls-files -s -- '*.sh')
  t_true "git lists tracked shell scripts" test -n "$listing"
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    mode=${line%% *}
    path=$(printf '%s\n' "$line" | cut -f2)
    if [ "$mode" != "100755" ]; then
      bad="${bad}${path} (${mode})"$'\n'
    fi
  done <<EOF_SHELL
$listing
EOF_SHELL
  t_eq "" "$bad" "every tracked *.sh is 100755"
}

job_block() {
  local name=$1
  awk -v name="$name" '
    $0 == "  " name ":" { on = 1; next }
    on && /^  [^ ]/ { exit }
    on { print }
  ' "$REPO/.github/workflows/ci.yml"
}

# Print the working-directory of the step in a job block that contains the given text.
step_dir() {
  local block=$1 needle=$2
  printf '%s\n' "$block" | awk -v needle="$needle" '
    /^      - / {
      if (in_step && found) { print dir; done = 1; exit }
      in_step = 1
      found = 0
      dir = ""
      next
    }
    in_step && /^        working-directory: / {
      dir = $0
      sub(/^        working-directory: /, "", dir)
    }
    in_step && index($0, needle) > 0 { found = 1 }
    END { if (!done && in_step && found) print dir }
  '
}

t_step_dir() {
  local block=$1 dir=$2 needle=$3 msg=$4
  t_eq "$dir" "$(step_dir "$block" "$needle")" "$msg"
}

job_block_reads_one_job() {
  local contract unknown
  contract=$(job_block contract)
  unknown=$(job_block does-not-exist)
  t_true "contract job block is not empty" test -n "$contract"
  t_match 'cargo xtask openapi --check' "$contract" "contract block contains openapi check"
  t_not_contains 'postgres:18' "$contract" "contract block excludes server postgres service"
  t_not_contains 'docker/ci/smoke.sh' "$contract" "contract block excludes docker smoke"
  t_eq "" "$unknown" "unknown job block is empty"
}

ci_contract_checks_all_shared_artifacts() {
  local block
  t_file "$REPO/.github/workflows/ci.yml"
  block=$(job_block contract)
  t_match 'cargo xtask openapi --check' "$block" "contract runs openapi check"
  t_match 'cargo xtask tokens --check' "$block" "contract runs tokens check"
  t_match 'cargo xtask catalog --check' "$block" "contract runs catalog check"
  t_match 'cargo xtask bridge --check' "$block" "contract runs bridge check"
  t_match 'flutter-version-file: app/pubspec\.yaml' "$block" "contract sets up Flutter from app/pubspec.yaml"
  t_match 'cargo install cargo-expand --version 1\.0\.131 --locked' "$block" "contract installs pinned cargo-expand"
  t_match 'cargo install flutter_rust_bridge_codegen --version 2\.13\.0 --locked' "$block" \
    "contract installs pinned flutter_rust_bridge_codegen"
  t_step_dir "$block" web 'pnpm install --frozen-lockfile' "contract installs web packages in web"
  t_step_dir "$block" backend 'cargo xtask openapi --check' "contract openapi check runs in backend"
  t_step_dir "$block" backend 'cargo xtask tokens --check' "contract tokens check runs in backend"
  t_step_dir "$block" backend 'cargo xtask catalog --check' "contract catalog check runs in backend"
  t_step_dir "$block" backend 'cargo xtask bridge --check' "contract bridge check runs in backend"
  t_step_dir "$block" backend 'cargo install cargo-expand' "contract cargo-expand install runs in backend"
  t_step_dir "$block" backend 'cargo install flutter_rust_bridge_codegen' \
    "contract flutter_rust_bridge_codegen install runs in backend"
}

ci_web_runs_audit_and_full_gate() {
  local block
  block=$(job_block web)
  t_true "web job block is not empty" test -n "$block"
  t_match 'pnpm install --frozen-lockfile' "$block" "web installs frozen lockfile"
  t_match 'pnpm audit --audit-level high' "$block" "web runs pnpm audit"
  t_match 'pnpm run typecheck' "$block" "web runs typecheck"
  t_match 'pnpm run lint' "$block" "web runs lint"
  t_match 'pnpm run format:check' "$block" "web runs format check"
  t_match 'pnpm run test' "$block" "web runs tests"
  t_match 'pnpm run build' "$block" "web runs build"
  t_step_dir "$block" web 'pnpm install --frozen-lockfile' "web install runs in web"
  t_step_dir "$block" web 'pnpm audit --audit-level high' "web audit runs in web"
  t_step_dir "$block" web 'pnpm run typecheck' "web typecheck runs in web"
  t_step_dir "$block" web 'pnpm run lint' "web lint runs in web"
  t_step_dir "$block" web 'pnpm run format:check' "web format check runs in web"
  t_step_dir "$block" web 'pnpm run test' "web test runs in web"
  t_step_dir "$block" web 'pnpm run build' "web build runs in web"
}

ci_app_runs_flutter_and_bridge_checks() {
  local block
  block=$(job_block app)
  t_true "app job block is not empty" test -n "$block"
  t_match 'postgres:18' "$block" "app has postgres 18 service"
  t_match 'flutter-version-file: app/pubspec\.yaml' "$block" "app sets up Flutter from app/pubspec.yaml"
  t_match 'java-version: "17"' "$block" "app sets up Java 17"
  t_match 'bash scripts/ci/rust-toolchain-sync\.sh' "$block" "app checks toolchain parity"
  t_match 'cargo metadata --locked' "$block" "app rejects a stale bridge Cargo.lock"
  t_match 'flutter pub get --enforce-lockfile --suppress-analytics' "$block" "app rejects a stale pubspec.lock"
  t_match 'flutter gen-l10n --suppress-analytics' "$block" "app regenerates localizations"
  t_match 'git add --intent-to-add -- lib/l10n/generated' "$block" "app localization diff includes uncommitted files"
  t_match 'git diff --exit-code -- lib/l10n/generated' "$block" "app checks localization staleness"
  t_match 'dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test' "$block" \
    "app checks Dart formatting"
  t_match 'flutter analyze --suppress-analytics' "$block" "app analyzes Flutter"
  t_match 'flutter test --suppress-analytics' "$block" "app tests Flutter"
  t_match 'dart --suppress-analytics test' "$block" "app tests Cargokit build_tool"
  t_match 'cargo fmt --check' "$block" "app checks bridge formatting"
  t_match 'cargo deny check' "$block" "app checks bridge dependencies"
  t_match 'bash scripts/ci/bridge-clippy\.sh' "$block" "app runs bridge clippy"
  t_match 'cargo test --lib' "$block" "app runs bridge unit tests"
  t_match 'cargo test --features testkit --test bridge' "$block" "app runs bridge integration tests"
  t_step_dir "$block" "" 'bash scripts/ci/rust-toolchain-sync.sh' "app toolchain parity runs at repo root"
  t_step_dir "$block" app/rust 'rustup target add' "app Rust targets install in app/rust"
  t_step_dir "$block" app/rust 'cargo metadata --locked' "app bridge lockfile check runs in app/rust"
  t_step_dir "$block" app 'flutter pub get' "app pub get runs in app"
  t_step_dir "$block" app 'flutter gen-l10n' "app localization generation runs in app"
  t_step_dir "$block" app 'git add --intent-to-add -- lib/l10n/generated' "app localization intent-to-add runs in app"
  t_step_dir "$block" app 'git diff --exit-code -- lib/l10n/generated' "app localization diff runs in app"
  t_step_dir "$block" app 'dart --suppress-analytics format' "app Dart format runs in app"
  t_step_dir "$block" app 'flutter analyze --suppress-analytics' "app Flutter analyze runs in app"
  t_step_dir "$block" app 'flutter test --suppress-analytics' "app Flutter tests run in app"
  t_step_dir "$block" app/rust_builder/cargokit/build_tool 'dart --suppress-analytics test' \
    "app Cargokit tests run in build_tool"
  t_step_dir "$block" app/rust 'cargo fmt --check' "app bridge formatting runs in app/rust"
  t_step_dir "$block" app/rust 'cargo deny check' "app bridge cargo-deny runs in app/rust"
  t_step_dir "$block" "" 'bash scripts/ci/bridge-clippy.sh' "app bridge clippy runs at repo root"
  t_step_dir "$block" app/rust 'cargo test --lib' "app bridge unit tests run in app/rust"
  t_step_dir "$block" app/rust 'cargo test --features testkit --test bridge' \
    "app bridge integration tests run in app/rust"
  t_step_dir "$block" app 'flutter build apk --release --flavor qa' "app QA APK builds in app"
  t_step_dir "$block" app 'flutter build apk --release --flavor production' "app production APK builds in app"
  t_step_dir "$block" "" 'bash app/tool/check-android-release.sh app/build/app/outputs/flutter-apk/app-qa-release.apk' \
    "app QA APK check runs at repo root"
  t_step_dir "$block" "" 'bash app/tool/check-android-release.sh app/build/app/outputs/flutter-apk/app-production-release.apk' \
    "app production APK check runs at repo root"
}

ci_app_checks_qa_and_production_apks_without_dev_trust() {
  local block wf
  block=$(job_block app)
  wf=$(cat "$REPO/.github/workflows/ci.yml")
  t_match 'bash app/tool/check-android-release\.sh app/build/app/outputs/flutter-apk/app-qa-release\.apk' "$block" \
    "app checks QA release APK"
  t_match 'bash app/tool/check-android-release\.sh app/build/app/outputs/flutter-apk/app-production-release\.apk' "$block" \
    "app checks production release APK"
  t_not_contains '--allow-dev-trust' "$wf" "ci.yml never allows dev trust"
}

codeql_covers_actions_js_ts_and_rust() {
  local wf
  t_file "$REPO/.github/workflows/codeql.yml"
  wf=$(cat "$REPO/.github/workflows/codeql.yml")
  t_match 'language: \[actions, javascript-typescript, rust\]' "$wf" "CodeQL matrix includes actions, JS/TS and Rust"
  t_match 'persist-credentials: false' "$wf" "CodeQL checkout does not persist credentials"
  t_match 'backend/\*\*/tests/\*\*' "$wf" "CodeQL ignores backend tests"
  t_match 'web/src/\*\*/\*\.test\.ts$' "$wf" "CodeQL ignores web .test.ts files"
  t_match 'web/src/\*\*/\*\.test\.tsx$' "$wf" "CodeQL ignores web .test.tsx files"
  t_match 'web/src/test/\*\*' "$wf" "CodeQL ignores web test helpers"
}

t_case job_block_reads_one_job job_block_reads_one_job
t_case ci_contract_checks_all_shared_artifacts ci_contract_checks_all_shared_artifacts
t_case ci_web_runs_audit_and_full_gate ci_web_runs_audit_and_full_gate
t_case ci_app_runs_flutter_and_bridge_checks ci_app_runs_flutter_and_bridge_checks
t_case ci_app_checks_qa_and_production_apks_without_dev_trust ci_app_checks_qa_and_production_apks_without_dev_trust
t_case codeql_covers_actions_js_ts_and_rust codeql_covers_actions_js_ts_and_rust
t_case toolchain_sync_matches_passes toolchain_sync_matches_passes
t_case toolchain_sync_handles_crlf_and_comments toolchain_sync_handles_crlf_and_comments
t_case toolchain_sync_fails_on_mismatch toolchain_sync_fails_on_mismatch
t_case toolchain_sync_rejects_missing_or_empty_channel toolchain_sync_rejects_missing_or_empty_channel
t_case bridge_clippy_runs_both_passes bridge_clippy_runs_both_passes
t_case bridge_clippy_failure_is_kept bridge_clippy_failure_is_kept
t_case bridge_clippy_unresolved_path_fails bridge_clippy_unresolved_path_fails
t_case android_release_clean_apk_passes android_release_clean_apk_passes
t_case android_release_extra_trust_anchor_fails android_release_extra_trust_anchor_fails
t_case android_release_every_config_variant_is_checked android_release_every_config_variant_is_checked
t_case android_release_debug_overrides_fails android_release_debug_overrides_fails
t_case android_release_missing_network_config_fails android_release_missing_network_config_fails
t_case android_release_unreadable_network_config_fails android_release_unreadable_network_config_fails
t_case android_release_missing_verifier_class_fails android_release_missing_verifier_class_fails
t_case android_release_missing_tls_init_class_fails android_release_missing_tls_init_class_fails
t_case android_release_allow_dev_trust_skips_config_but_keeps_dex_check android_release_allow_dev_trust_skips_config_but_keeps_dex_check
t_case android_release_empty_aapt2_output_fails android_release_empty_aapt2_output_fails
t_case shell_scripts_are_executable shell_scripts_are_executable
t_case clippy_passes_through clippy_passes_through
t_case clippy_failure_is_kept clippy_failure_is_kept
t_case clippy_unresolved_path_fails clippy_unresolved_path_fails
t_case testkit_absent_passes testkit_absent_passes
t_case testkit_present_fails testkit_present_fails
t_case testkit_early_in_a_large_tree_fails testkit_early_in_a_large_tree_fails
t_case testkit_tree_failure_fails testkit_tree_failure_fails
t_case testkit_empty_tree_fails testkit_empty_tree_fails
t_case openapi_no_tag_is_a_notice openapi_no_tag_is_a_notice
t_case openapi_shallow_clone_fails openapi_shallow_clone_fails
t_case openapi_picks_the_newest_tag openapi_picks_the_newest_tag
t_case openapi_release_beats_its_candidate openapi_release_beats_its_candidate
t_case openapi_breaking_fails openapi_breaking_fails
t_case openapi_removals_are_breaking openapi_removals_are_breaking
t_case openapi_tag_without_a_document_fails openapi_tag_without_a_document_fails
t_case actions_are_pinned actions_are_pinned
t_case ci_runners_are_exact ci_runners_are_exact
t_case ci_cancels_only_pull_requests ci_cancels_only_pull_requests
t_case ci_tests_the_server_alone ci_tests_the_server_alone
t_done
