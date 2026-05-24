# 安装

支持源码编译和 Docker 容器两种部署方式。

---

## 源码编译

### 前置依赖

- **Rust** ≥ 1.77（[rustup](https://rustup.rs) 安装）
- **LLM 服务**：Ollama / llama.cpp / 任意 OpenAI 兼容 API

### 编译

```bash
git clone <repo-url> agent4
cd agent4

# Debug 构建（快速迭代）
cargo build

# Release 构建（LTO + 优化）
cargo build --release
```

二进制位于 `target/release/agent4`。

### 验证

```bash
./target/release/agent4 --version
./target/release/agent4 init
```

---

## Docker 部署

### 构建镜像

```bash
docker build -t agent4:latest .
```

### 启动容器

```bash
docker run -d \
  --name agent4 \
  -p 8080:8080 \
  -v $(pwd)/config:/app/config \
  agent4:latest
```

### docker-compose

```yaml
# docker-compose.yml
version: "3.8"
services:
  agent4:
    build: .
    ports:
      - "8080:8080"
    volumes:
      - ./config:/app/config
    restart: unless-stopped
```

```bash
docker-compose up -d
```

---

## 模型服务

agent4 不包含模型推理引擎，需要单独部署 LLM 服务。

### Ollama（推荐）

```bash
# 安装 Ollama
curl -fsSL https://ollama.com/install.sh | sh

# 拉取模型
ollama pull qwen2.5:7b

# 启动（默认端口 11434）
ollama serve
```

配置 agent4 使用 Ollama：

```json
{
  "base_url": "http://127.0.0.1:11434/v1",
  "model_name": "qwen2.5:7b"
}
```

### llama.cpp

```bash
# 编译 llama.cpp server
git clone https://github.com/ggerganov/llama.cpp
cd llama.cpp && make server -j

# 启动
./server -m models/qwen2.5-7b.Q4_K_M.gguf --port 8081
```

### vLLM / SGLang

任意兼容 OpenAI `/v1/chat/completions` API 的服务均可直接使用，只需在 `config/app.json` 中配置 `base_url` 和 `api_key`。

---

## 安装 mkdocs（文档站点）

agent4 的用户文档使用 mkdocs-material 构建：

```bash
# 安装 uv（Python 包管理器）
curl -LsSf https://astral.sh/uv/install.sh | sh

# 安装 mkdocs + material 主题（使用清华镜像）
uv tool install mkdocs \
  --with mkdocs-material \
  --index-url https://pypi.tuna.tsinghua.edu.cn/simple

# 构建文档
mkdocs build

# 本地预览
mkdocs serve
```

!!! tip "版本要求"
    Python ≥ 3.9，uv 会自动管理 Python 版本。
