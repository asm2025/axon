# I6 verification (human checks)

## Real build context excludes secret files (I6 exit)

- **Item:** on a machine with an unpacked vault (`!ref/vault/`), a development certificate (`docker/shared/nginx/certs/`), and `backend/config/local.toml`, build a throwaway image that copies the entire build context and list its files. Confirm none of the paths `.dockerignore` excludes appear (`!ref/`, `!tmp/`, `.git/`, `.env`, `docker/.env`, `docker/shared/nginx/certs/`, `docker/zitadel/machinekey/`, `backend/config/local.toml`, `**/target/`, `web/node_modules/`, `web/dist/`, `app/`, `deploy/`, or any `.key`, `.pem`, `.crt`, `.p12`, `.pfx`, `.jks`, `.keystore` or `.env` file).

  Run from the repository root:

  ```bash
  printf 'FROM busybox\nCOPY . /ctx\n' | docker build -f - -t axon-context-check .
  # Two slashes, because Git Bash on Windows rewrites /ctx to a Windows path.
  docker run --rm axon-context-check find //ctx -type f
  docker rmi axon-context-check
  ```

- **Why an agent cannot:** the contract reserves checking real secret files in the build context for a person; `bash docker/ci/check.sh context` covers the same paths with decoys.
- **Trigger:** I6 exit.
- **Resolved:** 2026-12-24: the user asked an agent to run the commands above and accepted the result. The context held 263 files (260 in `backend/`, 3 in `docker/web/`) and none of the excluded paths or file types, with the unpacked vault, the development certificates and `backend/config/local.toml` on disk. `.env`, `docker/.env`, `web/node_modules/` and `web/dist/` did not exist on that machine and `app/` was empty, so the run did not exercise those rules.
