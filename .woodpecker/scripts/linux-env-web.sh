# Sourced by every step of linux-web.yaml: `. .woodpecker/scripts/linux-env-web.sh` (POSIX sh: the steps run under dash, which
# ignores arguments to `.`). The cache root is on the overlord-ci-cache volume, which the agent keeps between runs.
export CI_CACHE_ROOT=/cache/web
export PATH="$CI_CACHE_ROOT/bin:$PATH"
export BUN_INSTALL_CACHE_DIR="$CI_CACHE_ROOT/bun"
export VITEST_FS_MODULE_CACHE_PATH="$CI_CACHE_ROOT/vitest"
export VITEST_MAX_WORKERS=4

