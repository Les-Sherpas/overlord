# Sourced by every web-gate step of .github/workflows/pr.yml and main.yml (POSIX sh). The runner is a fresh VM; the
# bun cache and vitest's fork-pool module cache live under $CI_CACHE_ROOT, carried between runs by actions/cache.
export CI_CACHE_ROOT="$HOME/.ci-cache/web"
export PATH="$CI_CACHE_ROOT/bin:$PATH"
export BUN_INSTALL_CACHE_DIR="$CI_CACHE_ROOT/bun"
export VITEST_FS_MODULE_CACHE_PATH="$CI_CACHE_ROOT/vitest"
export VITEST_MAX_WORKERS=4
