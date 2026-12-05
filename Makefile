# Shortcuts to run and install the desktop and mobile apps.
# DEVICE is an id or name from `flutter devices` (`make devices`); without it Flutter picks one.

DEVICE ?=
DEVICE_FLAG := $(if $(DEVICE),-d "$(DEVICE)")

.PHONY: help desktop mobile devices install-desktop install-mobile test

help:
	@echo "make desktop                       run the desktop app"
	@echo "make mobile [DEVICE=<id|name>]     run the mobile app (debug, hot reload)"
	@echo "make devices                       list the devices Flutter sees"
	@echo "make install-desktop               install the desktop app (~/Applications on macOS, ~/.local on Linux)"
	@echo "make install-mobile [DEVICE=...]   build and install the mobile app on a device"
	@echo "make test                          run the library and bridge tests"

desktop:
	cargo run --release

mobile:
	cd mobile && flutter run $(DEVICE_FLAG)

devices:
	flutter devices

install-desktop:
ifeq ($(shell uname),Darwin)
	scripts/bundle-macos.sh --install
else
	scripts/install-linux.sh
endif

install-mobile:
	scripts/install-mobile.sh "$(DEVICE)"

test:
	cargo test --release
	cd mobile/rust && cargo test --release
