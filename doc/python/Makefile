CC       = gcc
STD      = -std=c11
WARN     = -Wall -Wextra -Wpedantic
OPT      = -O2
LIBS     = -lm
TARGET   = agent3_minimal
SRC      = agent3_minimal.c
TEST_SRC = test_agent3.c
TEST_TGT = test_agent3
BENCH_SRC = bench_agent3.c
BENCH_TGT = bench_agent3

.PHONY: all run clean test bench slides reveal

all: $(TARGET)

$(TARGET): $(SRC)
	$(CC) $(STD) $(WARN) $(OPT) -o $@ $< $(LIBS)

run: $(TARGET)
	./$(TARGET)

test: $(TEST_TGT)
	./$(TEST_TGT)

bench: $(BENCH_TGT)
	./$(BENCH_TGT)

$(TEST_TGT): $(TEST_SRC)
	$(CC) $(STD) $(WARN) -O0 -g -o $@ $< $(LIBS)

$(BENCH_TGT): $(BENCH_SRC)
	$(CC) $(STD) $(WARN) $(OPT) -o $@ $< $(LIBS)

reveal:
	python3 md2reveal.py TEST-REPORT.slides.md -o slides.html
	@echo "✅ slides.html 已生成 ($(shell python3 -c "print(sum(1 for l in open('TEST-REPORT.slides.md') if l.strip()=='---')-1)") 页)"
	@echo "   在浏览器打开 slides.html 即可演示"

slides: TEST-REPORT.slides.md
	@if command -v marp >/dev/null 2>&1; then \
		echo "=== 生成 slides 版本 ==="; \
		marp --theme-set default --html --allow-local-files \
			-o TEST-REPORT.slides.pdf $< 2>&1; \
		echo "✅ PDF: TEST-REPORT.slides.pdf"; \
		marp --theme-set default --html --allow-local-files \
			-o TEST-REPORT.slides.html $< 2>&1; \
		echo "✅ HTML: TEST-REPORT.slides.html"; \
	else \
		echo "⚠️  marp CLI 未安装。请执行:"; \
		echo "   npm i -g @marp-team/marp-cli"; \
		echo "   或"; \
		echo "   在 VS Code 中安装 Marp for VS Code 扩展,"; \
		echo "   打开 TEST-REPORT.slides.md 后点击 'Preview' → 'Export Slide Deck'"; \
		echo ""; \
		echo "   替代工具: pandoc (通用):"; \
		echo "     pandoc TEST-REPORT.slides.md -t revealjs -o slides.html --standalone"; \
		echo "     pandoc TEST-REPORT.slides.md -o slides.pdf --pdf-engine=weasyprint"; \
	fi

clean:
	rm -f $(TARGET) $(TEST_TGT) $(BENCH_TGT) TEST-REPORT.slides.pdf TEST-REPORT.slides.html
