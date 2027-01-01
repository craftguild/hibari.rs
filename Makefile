include standards/make/common.mk

ifneq ($(wildcard .craftguild/cmake/cmake/data/bin/cmake),)
export CMAKE ?= $(abspath .craftguild/cmake/cmake/data/bin/cmake)
endif

.PHONY: dependencies contracts tools
setup: dependencies
dependencies:
	cargo fetch --locked
	npm ci --ignore-scripts
	npm run codegen
	npx playwright install chromium

tools:
	node scripts/setup-chigiri.mjs
	.tools/chigiri rust --version

contracts:
	CARGO_TARGET_DIR="$(abspath .craftguild/chigiri-cache/target)" .tools/chigiri rust update --manifest chigiri.toml
	.tools/chigiri rust check --manifest chigiri.toml
	npm run codegen
