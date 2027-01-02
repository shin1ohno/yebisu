.PHONY: test lint migrate run
test:
	pytest -q
lint:
	ruff check app tests
	mypy app
migrate:
	psql "$$DATABASE_URL" -f migrations/$(N).sql
run:
	uv run uvicorn app.main:app --reload
