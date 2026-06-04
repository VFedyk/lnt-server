IMAGE := lnt-server:latest
CONTAINER := lnt-server

.PHONY: build prepare docker run redeploy initdb

initdb:
	mkdir -p data
	cargo sqlx database create
	cargo sqlx migrate run

build:
	cargo build --release

prepare:
	cargo sqlx prepare

docker: prepare
	docker buildx build -t $(IMAGE) .

run:
	docker run -p 5646:3000 -v $(PWD)/data:/app/data \
		--user $$(id -u):$$(id -g) --name $(CONTAINER) $(IMAGE)

redeploy: docker
	docker stop $(CONTAINER) 2>/dev/null || true
	docker rm $(CONTAINER) 2>/dev/null || true
	mkdir -p $(PWD)/data
	docker run -d -p 5646:3000 -v $(PWD)/data:/app/data \
		--user $$(id -u):$$(id -g) --name $(CONTAINER) $(IMAGE)
	@sleep 2
	@if [ "$$(docker inspect -f '{{.State.Running}}' $(CONTAINER) 2>/dev/null)" = "true" ]; then \
		echo "✓ $(CONTAINER) is running"; \
	else \
		echo "✗ $(CONTAINER) failed to start — logs:"; \
		docker logs $(CONTAINER); \
		exit 1; \
	fi

