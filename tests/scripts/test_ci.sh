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
  local wf="$REPO/.github/workflows/ci.yml" server_lines ws_lines line
  t_file "$wf"
  [ -f "$wf" ] || return 0
  server_lines=$(grep -En 'cargo test.*-p axon-server' "$wf" || true)
  t_true "ci.yml runs cargo test -p axon-server" test -n "$server_lines"
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    t_match ':[[:space:]]*(run:[[:space:]]*)?cargo test -p axon-server[[:space:]]*$' "$line" "axon-server runs alone: $line"
  done <<EOF_SERVER
$server_lines
EOF_SERVER
  ws_lines=$(grep -En 'cargo test.*--workspace' "$wf" || true)
  t_true "ci.yml runs cargo test --workspace" test -n "$ws_lines"
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    t_match '--exclude axon-server' "$line" "workspace test excludes axon-server: $line"
  done <<EOF_WS
$ws_lines
EOF_WS
}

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
