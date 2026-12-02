SHELL := /usr/bin/env bash
.PHONY: check test build package clean

TARGET := wasm32-wasip1
HOST_TARGET := $(shell rustc -vV | sed -n 's/^host: //p')
PLUGIN_NAME := navidrome-sonosphere-plugin
WASM := target/$(TARGET)/release/$(subst -,_,$(PLUGIN_NAME)).wasm

check:
	cargo fmt --check
	cargo clippy --locked --target $(HOST_TARGET) --all-targets -- -D warnings

test:
	cargo test --locked --target $(HOST_TARGET)

build:
	cargo build --locked --release --target $(TARGET)

package: build
	@set -e; \
	dir=$$(mktemp -d .package.XXXXXX); \
	trap 'rm -rf "$$dir"' EXIT; \
	cp "$(WASM)" "$$dir/plugin.wasm"; \
	zip -j "$$dir/$(PLUGIN_NAME).ndp" manifest.json "$$dir/plugin.wasm" LICENSE; \
	unzip -t "$$dir/$(PLUGIN_NAME).ndp"; \
	mv "$$dir/$(PLUGIN_NAME).ndp" "$(PLUGIN_NAME).ndp"

clean:
	cargo clean
	rm -f $(PLUGIN_NAME).ndp
