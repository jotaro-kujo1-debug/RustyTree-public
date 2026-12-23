.PHONY: build deploy run clean

build:
	./build.sh

deploy:
	./deploy-vm.sh

run:
	./run.sh $(APP)

clean:
	cargo clean
	rm -f /tmp/.wine-nt-transport /tmp/.wine-*wine-server
