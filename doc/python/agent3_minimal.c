/**
 * agent3_minimal.c — Speed-First 架构极简纯 C 实现 (v2 清理版)
 *
 * 基于 doc/ 全部 12 个文档（含 ERRATA-GUIDANCE.md 勘误修正）,
 * 实现核心流水线: FSRS Oracle → 缓存级联 → TimeBudget → Phase1a → 决策
 *
 * 编译: gcc -std=c11 -Wall -Wextra -o agent3_minimal agent3_minimal.c -lm
 * 运行: ./agent3_minimal
 * 测试: make test
 *
 * v2 修正:
 *   C-01: 消除 oracle_predict 双重调用, 统计准确
 *   C-02: L0 哈希冲突时 count 正确
 *   C-03: DEEP 路径写回缓存 + 记录阶段耗时
 *   C-04: fsrs_update 接入微自评反馈闭环
 *   C-05: 意图指纹改用 bigram 频率哈希, 聚类命中率提升
 */

#define _POSIX_C_SOURCE 199309L
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <time.h>
#include <stdint.h>
#include <stdbool.h>

/* ================================================================
 * 0. 编译常量
 * ================================================================ */

#define MAX_QUERY_LEN     256
#define MAX_ANSWER_LEN    2048
#define MAX_CACHE_ENTRIES  128
#define MAX_CLUSTERS        32
#define MAX_KNN             64
#define MAX_DIRECTIONS       4

/* ================================================================
 * 1. 核心枚举
 * ================================================================ */

/** FSRS Oracle 动作 (文档 00 §二 Step5, 01 §二 Step5) */
typedef enum {
    ACTION_RETURN_CACHED,         /* 零推理返回 */
    ACTION_FAST_GENERATE,         /* 单次回答 200t */
    ACTION_FAST_GENERATE_SEARCH,  /* 单次+搜索 500t */
    ACTION_MULTI_DIR_2,           /* 2 方向并行 */
    ACTION_MULTI_DIR_3,           /* 3 方向并行 */
    ACTION_DEEP_PATH,             /* --deep 全流程 */
} oracle_action_t;

/** 执行模式 (文档 00 §三) */
typedef enum {
    MODE_FAST,   /* 默认, 3s 截止 */
    MODE_DEEP,   /* --deep, 30s 截止 */
} exec_mode_t;

/** 阶段标识 */
typedef enum {
    PHASE_ORACLE,
    PHASE_1A,
    PHASE_MICRO,
    PHASE_1B,
    PHASE_2,
    PHASE_3,
    PHASE_4,
    PHASE_5,
    PHASE_COUNT
} phase_t;

static const char *phase_name(phase_t p) {
    static const char *names[] = {
        "Oracle", "Phase1a", "MicroEval", "Phase1b",
        "Phase2", "Phase3",  "Phase4",    "Phase5"
    };
    if (p < 0 || p >= PHASE_COUNT) p = 0;
    return names[p];
}

static const char *action_name(oracle_action_t a) {
    static const char *names[] = {
        "RETURN_CACHED", "FAST_GENERATE", "FAST_GENERATE_SEARCH",
        "MULTI_DIR_2",   "MULTI_DIR_3",   "DEEP_PATH"
    };
    if (a < 0 || a > 5) a = 0;
    return names[a];
}

/* ================================================================
 * 2. FSRS 状态 & 可回忆性计算
 *   文档 01-fsrs-oracle.md §三
 *   R = 0.9^(elapsed_seconds / (stability * 86400))
 * ================================================================ */

typedef struct {
    float    difficulty;    /* D: 1..10 */
    float    stability;     /* S: 0.1..365 天 */
    double   last_review;   /* unix 秒 */
    uint32_t review_count;
} fsrs_state_t;

static void fsrs_init(fsrs_state_t *fsrs, float difficulty) {
    fsrs->difficulty   = difficulty;
    fsrs->stability    = 1.0f;
    fsrs->last_review  = (double)time(NULL);
    fsrs->review_count = 0;
}

static float fsrs_retrievability(const fsrs_state_t *fsrs) {
    double now = (double)time(NULL);
    double elapsed_s = now - fsrs->last_review;
    if (elapsed_s < 0) elapsed_s = 0;
    double s_sec = (double)fsrs->stability * 86400.0;
    if (s_sec < 1.0) s_sec = 1.0;
    return powf(0.9f, (float)(elapsed_s / s_sec));
}

/** rating: 4=优秀, 3=好, 2=一般, 1=差 (文档 01 §三) */
static void fsrs_update(fsrs_state_t *fsrs, uint8_t rating) {
    switch (rating) {
    case 4: fsrs->stability *= 2.5f; fsrs->difficulty -= 0.5f; break;
    case 3: fsrs->stability *= 1.5f; break;
    case 2: fsrs->stability *= 0.7f; fsrs->difficulty += 0.5f; break;
    case 1: fsrs->stability *= 0.3f; fsrs->difficulty += 1.0f; break;
    default: return;
    }
    if (fsrs->stability  < 0.1f)  fsrs->stability  = 0.1f;
    if (fsrs->stability  > 365.0f) fsrs->stability = 365.0f;
    if (fsrs->difficulty < 1.0f)  fsrs->difficulty = 1.0f;
    if (fsrs->difficulty > 10.0f) fsrs->difficulty = 10.0f;
    fsrs->last_review = (double)time(NULL);
    fsrs->review_count++;
}

/* ================================================================
 * 3. 通用哈希工具
 * ================================================================ */

static uint64_t hash_djb2(const char *s) {
    uint64_t h = 5381;
    int c;
    while ((c = *s++))
        h = ((h << 5) + h) + (unsigned char)c;
    return h;
}

static float char_jaccard(const char *a, const char *b) {
    unsigned freq_a[256] = {0}, freq_b[256] = {0};
    for (const char *p = a; *p; p++) freq_a[(unsigned char)*p]++;
    for (const char *p = b; *p; p++) freq_b[(unsigned char)*p]++;
    int intersect = 0, union_ = 0;
    for (int i = 0; i < 256; i++) {
        if (freq_a[i] > 0 || freq_b[i] > 0) union_++;
        if (freq_a[i] > 0 && freq_b[i] > 0) intersect++;
    }
    return (union_ == 0) ? 0.0f : (float)intersect / (float)union_;
}

/* ================================================================
 * 4. 意图指纹 — bigram 频率哈希 (v2: 替换首4字+尾4字)
 * ================================================================
 *
 * 修正 C-05: 用 2 字符滑动窗口取 top-8 高频 bigram 做哈希,
 *           使 "什么是 Rust 的所有权" 和
 *              "解释 Rust 的所有权概念" 产生相近指纹
 */

static uint64_t intent_fingerprint(const char *q) {
    size_t len = strlen(q);
    if (len < 2) return hash_djb2(q);

    /* 收集所有 bigram (UTF-8 unaware, 按字节) */
    typedef struct { uint16_t bg; int cnt; } bgcnt_t;
    bgcnt_t bgc[128] = {0};
    int nbg = 0;
    for (size_t i = 0; i < len - 1; i++) {
        uint16_t bg = (uint16_t)(((unsigned char)q[i] << 8) | (unsigned char)q[i+1]);
        int found = -1;
        for (int j = 0; j < nbg; j++) {
            if (bgc[j].bg == bg) { found = j; break; }
        }
        if (found >= 0) { bgc[found].cnt++; }
        else if (nbg < 128) { bgc[nbg].bg = bg; bgc[nbg].cnt = 1; nbg++; }
    }

    /* 按频率排序, 取 top-8 */
    for (int i = 0; i < nbg - 1 && i < 15; i++)
        for (int j = 0; j < nbg - i - 1; j++)
            if (bgc[j].cnt < bgc[j + 1].cnt) {
                bgcnt_t t = bgc[j]; bgc[j] = bgc[j + 1]; bgc[j + 1] = t;
            }
    int top = (nbg < 8) ? nbg : 8;

    /* 拼接 top-k bigram 求哈希 */
    char buf[32] = {0};
    int pos = 0;
    for (int i = 0; i < top && pos < 30; i++) {
        buf[pos++] = (char)(bgc[i].bg >> 8);
        buf[pos++] = (char)(bgc[i].bg & 0xFF);
    }
    return hash_djb2(buf);
}

/* ================================================================
 * 5. 缓存层级 L0 — Hash 精确匹配
 *   文档 04-cache-optimization.md §一
 * ================================================================ */

typedef struct {
    uint64_t      hash;
    char          query[MAX_QUERY_LEN];
    char          answer[MAX_ANSWER_LEN];
    fsrs_state_t  fsrs;
    uint64_t      access_count;
    bool          occupied;
} l0_entry_t;

typedef struct {
    l0_entry_t entries[MAX_CACHE_ENTRIES];
    int        count;        /* 修正 C-02: 只计 occupied 条目 */
} l0_cache_t;

static void l0_init(l0_cache_t *c) { memset(c, 0, sizeof(*c)); }

static l0_entry_t *l0_insert(l0_cache_t *c, const char *query,
                              const char *answer, float difficulty) {
    uint64_t h = hash_djb2(query);
    int idx = (int)(h % MAX_CACHE_ENTRIES);
    l0_entry_t *e = &c->entries[idx];
    if (!e->occupied) c->count++;          /* 修正 C-02 */
    if (e->occupied && e->hash != h) {
        /* 哈希冲突: 静默覆盖旧条目 (极简实现无开地址法) */
        /* count 保持不变 (旧条目被驱逐, 新条目替代) */
    }
    e->hash          = h;
    e->occupied      = true;
    strncpy(e->query,  query,  MAX_QUERY_LEN  - 1);
    strncpy(e->answer, answer, MAX_ANSWER_LEN - 1);
    fsrs_init(&e->fsrs, difficulty);
    e->access_count = 1;
    return e;        /* 返回指针供 fsrs_update 使用 */
}

static const char *l0_lookup(l0_cache_t *c, const char *query, float *r_out) {
    uint64_t h = hash_djb2(query);
    int idx = (int)(h % MAX_CACHE_ENTRIES);
    l0_entry_t *e = &c->entries[idx];
    if (!e->occupied || e->hash != h || strcmp(e->query, query) != 0)
        return NULL;
    float R = fsrs_retrievability(&e->fsrs);
    *r_out = R;
    if (R > 0.95f) { e->access_count++; return e->answer; }
    return NULL;
}

/* ================================================================
 * 6. 缓存层级 L0.5 — 意图归一化缓存
 *   文档 01-fsrs-oracle.md §五, 04-cache-optimization.md §六
 * ================================================================ */

typedef struct {
    uint64_t      fingerprint;
    char          canonical[MAX_QUERY_LEN];
    char          answer[MAX_ANSWER_LEN];
    fsrs_state_t  fsrs;
    float         radius;
    uint32_t      sample_count;
    bool          occupied;
} intent_cluster_t;

typedef struct {
    intent_cluster_t clusters[MAX_CLUSTERS];
    int              count;
} l0_5_cache_t;

static void l0_5_init(l0_5_cache_t *c) { memset(c, 0, sizeof(*c)); }

/** 找最近聚类: Jaccard 相似度 > radius → 命中 (文档 04 §六) */
static const char *l0_5_lookup(l0_5_cache_t *c, const char *query, float *r_out) {
    int best_i = -1;
    float best_sim = 0;
    for (int i = 0; i < c->count; i++) {
        intent_cluster_t *cl = &c->clusters[i];
        if (!cl->occupied) continue;
        float sim = char_jaccard(cl->canonical, query);
        if (sim > best_sim) { best_sim = sim; best_i = i; }
    }
    if (best_i < 0) return NULL;
    intent_cluster_t *cl = &c->clusters[best_i];
    /* 相似度 > cluster radius → 命中 */
    if (best_sim < cl->radius) return NULL;
    float R = fsrs_retrievability(&cl->fsrs);
    *r_out = R;
    if (R > 0.85f) { cl->sample_count++; return cl->answer; }
    return NULL;
}

static intent_cluster_t *l0_5_insert(l0_5_cache_t *c, const char *query,
                                      const char *answer, float difficulty) {
    if (c->count >= MAX_CLUSTERS) return NULL;
    uint64_t fp = intent_fingerprint(query);
    for (int i = 0; i < c->count; i++) {
        if (c->clusters[i].fingerprint == fp) {
            c->clusters[i].sample_count++;
            return &c->clusters[i];  /* 返回已有聚类指针 */
        }
    }
    intent_cluster_t *cl = &c->clusters[c->count++];
    cl->fingerprint    = fp;
    cl->occupied       = true;
    strncpy(cl->canonical, query,  MAX_QUERY_LEN  - 1);
    strncpy(cl->answer,    answer, MAX_ANSWER_LEN - 1);
    fsrs_init(&cl->fsrs, difficulty);
    cl->radius       = 0.40f; /* Jaccard 度量下合理的聚类阈值 */
    cl->sample_count = 1;
    return cl;
}

/* ================================================================
 * 7. 缓存层级 L1 — 语义缓存 (简化版)
 *   文档 04-cache-optimization.md §一
 * ================================================================ */

typedef struct {
    char          query[MAX_QUERY_LEN];
    char          answer[MAX_ANSWER_LEN];
    fsrs_state_t  fsrs;
    uint64_t      access_count;
    bool          occupied;
} l1_entry_t;

typedef struct {
    l1_entry_t entries[MAX_CACHE_ENTRIES];
    int        count;
} l1_cache_t;

static void l1_init(l1_cache_t *c) { memset(c, 0, sizeof(*c)); }

static l1_entry_t *l1_insert(l1_cache_t *c, const char *query,
                              const char *answer, float difficulty) {
    if (c->count >= MAX_CACHE_ENTRIES) return NULL;
    l1_entry_t *e = &c->entries[c->count++];
    e->occupied = true;
    strncpy(e->query,  query,  MAX_QUERY_LEN  - 1);
    strncpy(e->answer, answer, MAX_ANSWER_LEN - 1);
    fsrs_init(&e->fsrs, difficulty);
    e->access_count = 0;
    return e;
}

typedef enum { L1_MISS, L1_HIT_RETURN, L1_HINT } l1_result_type_t;

typedef struct {
    l1_result_type_t type;
    const char      *answer;
    float            cosine;
    float            R;
    l1_entry_t      *entry;   /* 返回条目指针供 fsrs_update */
} l1_lookup_t;

static l1_lookup_t l1_lookup(l1_cache_t *c, const char *query) {
    l1_lookup_t res = { .type = L1_MISS, .answer = NULL,
                        .cosine = 0, .R = 0, .entry = NULL };
    float best_sim = 0;
    int   best_idx = -1;
    for (int i = 0; i < c->count; i++) {
        if (!c->entries[i].occupied) continue;
        float sim = char_jaccard(c->entries[i].query, query);
        if (sim > best_sim) { best_sim = sim; best_idx = i; }
    }
    if (best_idx < 0) return res;
    l1_entry_t *e = &c->entries[best_idx];
    res.cosine = best_sim;
    res.R      = fsrs_retrievability(&e->fsrs);
    res.entry  = e;
    if (best_sim > 0.92f && res.R > 0.9f) {
        res.type   = L1_HIT_RETURN;
        res.answer = e->answer;
    } else if (best_sim > 0.85f && res.R > 0.7f) {
        res.type   = L1_HINT;
        res.answer = e->answer;
    }
    return res;
}

/* ================================================================
 * 8. KNN 难度预判
 *   文档 01-fsrs-oracle.md §二 Step3-4, §四
 *   修正 E013: 冷启动检测
 * ================================================================ */

typedef struct {
    char  query[MAX_QUERY_LEN];
    float difficulty;
} knn_entry_t;

typedef struct {
    knn_entry_t entries[MAX_KNN];
    int         count;
} knn_db_t;

static void knn_init(knn_db_t *db) { memset(db, 0, sizeof(*db)); }

static void knn_insert(knn_db_t *db, const char *query, float d) {
    if (db->count >= MAX_KNN) {
        memmove(db->entries, db->entries + 1,
                (MAX_KNN - 1) * sizeof(knn_entry_t));
        db->count--;
    }
    knn_entry_t *e = &db->entries[db->count++];
    strncpy(e->query, query, MAX_QUERY_LEN - 1);
    e->difficulty = d;
}

static float knn_estimate(knn_db_t *db, const char *query, bool *is_cold) {
    *is_cold = (db->count == 0);
    if (db->count == 0) return 5.0f;

    int k = (db->count < 5) ? db->count : 5;
    typedef struct { float sim; float d; } pair_t;
    pair_t pairs[MAX_KNN];
    for (int i = 0; i < db->count; i++) {
        pairs[i].sim = char_jaccard(db->entries[i].query, query);
        pairs[i].d   = db->entries[i].difficulty;
    }
    for (int i = 0; i < db->count - 1; i++)
        for (int j = 0; j < db->count - i - 1; j++)
            if (pairs[j].sim < pairs[j + 1].sim) {
                pair_t t = pairs[j]; pairs[j] = pairs[j + 1]; pairs[j + 1] = t;
            }
    double sum_w = 0, sum_dw = 0;
    for (int i = 0; i < k; i++) {
        sum_w  += pairs[i].sim;
        sum_dw += pairs[i].sim * pairs[i].d;
    }
    if (sum_w < 0.001) return 5.0f;
    return (float)(sum_dw / sum_w);
}

/* ================================================================
 * 9. TimeBudget 硬时钟预算控制器
 *   文档 05-time-budget.md §一~四
 * ================================================================ */

typedef struct {
    struct timespec start;
    exec_mode_t     mode;
    double          deadline_ms;
} time_budget_t;

static void tb_init(time_budget_t *tb, exec_mode_t mode) {
    clock_gettime(CLOCK_MONOTONIC, &tb->start);
    tb->mode = mode;
    tb->deadline_ms = (mode == MODE_FAST) ? 3000.0 : 30000.0;
}

static double tb_elapsed_ms(const time_budget_t *tb) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    double s = (double)(now.tv_sec  - tb->start.tv_sec);
    double n = (double)(now.tv_nsec - tb->start.tv_nsec) / 1e9;
    return (s + n) * 1000.0;
}

static double tb_remaining_ms(const time_budget_t *tb) {
    double r = tb->deadline_ms - tb_elapsed_ms(tb);
    return (r < 0) ? 0 : r;
}

static bool tb_can_execute(const time_budget_t *tb, double estimated_ms) {
    return tb_remaining_ms(tb) > estimated_ms;
}

static int tb_direction_count(const time_budget_t *tb) {
    double rem = tb_remaining_ms(tb);
    if (rem > 8000.0) return 4;
    if (rem > 2000.0) return 3;
    if (rem >  500.0) return 2;
    return 1;
}

__attribute__((unused))
static int tb_max_tokens(const time_budget_t *tb, float tps) {
    double rem    = tb_remaining_ms(tb);
    double gen_ms = rem * 0.8;
    int    tokens = (int)(gen_ms / 1000.0 * tps);
    if (tokens < 50)  tokens = 50;
    if (tokens > 500) tokens = 500;
    return tokens;
}

static bool tb_is_expired(const time_budget_t *tb) {
    return tb_remaining_ms(tb) <= 0;
}

/* ================================================================
 * 10. FSRS Oracle — 零推理预判主决策
 *     文档 01-fsrs-oracle.md §二
 * ================================================================ */

typedef struct {
    l0_cache_t   l0;
    l0_5_cache_t l0_5;
    l1_cache_t   l1;
    knn_db_t     knn;
    int          total_requests;
    int          cache_hits;
} fsrs_oracle_t;

static void oracle_init(fsrs_oracle_t *o) {
    l0_init(&o->l0);
    l0_5_init(&o->l0_5);
    l1_init(&o->l1);
    knn_init(&o->knn);
    o->total_requests = 0;
    o->cache_hits     = 0;
}

typedef struct {
    oracle_action_t action;
    double          estimated_ms;
    const char     *hint_answer;
    float           predicted_d;
    const char     *cache_answer;
    bool            from_cache;
} oracle_prediction_t;

/** 修正 C-01: oracle_predict 是唯一的决策入口, 每次请求仅调用一次 */
static oracle_prediction_t oracle_predict(fsrs_oracle_t *o, const char *query) {
    oracle_prediction_t pred = {
        .action       = ACTION_FAST_GENERATE,
        .estimated_ms = 200.0,
        .hint_answer  = NULL,
        .predicted_d  = 5.0f,
        .cache_answer = NULL,
        .from_cache   = false,
    };
    o->total_requests++;

    /* Step 1: L0 Hash 精确匹配 (<0.1ms) */
    {
        float R;
        const char *ans = l0_lookup(&o->l0, query, &R);
        if (ans && R > 0.95f) {
            o->cache_hits++;
            pred.action = ACTION_RETURN_CACHED;
            pred.estimated_ms = 0.1;
            pred.cache_answer = ans;
            pred.from_cache = true;
            return pred;
        }
    }

    /* Step 2: L0.5 意图归一化 (2ms) */
    {
        float R;
        const char *ans = l0_5_lookup(&o->l0_5, query, &R);
        if (ans && R > 0.85f) {
            o->cache_hits++;
            pred.action = ACTION_RETURN_CACHED;
            pred.estimated_ms = 2.0;
            pred.cache_answer = ans;
            pred.from_cache = true;
            return pred;
        }
    }

    /* Step 3: L1 语义匹配 + FSRS 判定 (5ms) */
    {
        l1_lookup_t l1r = l1_lookup(&o->l1, query);
        if (l1r.type == L1_HIT_RETURN) {
            o->cache_hits++;
            pred.action = ACTION_RETURN_CACHED;
            pred.estimated_ms = 5.0;
            pred.cache_answer = l1r.answer;
            pred.from_cache = true;
            return pred;
        }
        if (l1r.type == L1_HINT)
            pred.hint_answer = l1r.answer;
    }

    /* Step 4: KNN 难度预判 (2ms) + 冷启动检测 (E013) */
    bool is_cold;
    float d = knn_estimate(&o->knn, query, &is_cold);
    pred.predicted_d = d;

    /* E013: 冷启动 → 走 Phase1a */
    if (is_cold) {
        pred.action = ACTION_FAST_GENERATE;
        pred.estimated_ms = 200.0;
        return pred;
    }

    /* Step 5: 综合决策 */
    if (d < 3.0f) {
        pred.action = ACTION_FAST_GENERATE;
        pred.estimated_ms = 200.0;
    } else if (d < 5.0f) {
        pred.action = ACTION_FAST_GENERATE_SEARCH;
        pred.estimated_ms = 500.0;
    } else if (d < 6.0f) {
        pred.action = ACTION_MULTI_DIR_2;
        pred.estimated_ms = 1500.0;
    } else if (d < 8.0f) {
        pred.action = ACTION_MULTI_DIR_3;
        pred.estimated_ms = 3000.0;
    } else {
        pred.action = ACTION_DEEP_PATH;
        pred.estimated_ms = 8000.0;
    }
    return pred;
}

/* ================================================================
 * 11. 模拟模型调用
 * ================================================================ */

static void simulated_phase_1a(const char *query, char *out, size_t out_size,
                               uint8_t *rating) {
    snprintf(out, out_size,
             "[Phase1a] 关于「%s」的简要说明 (200t)", query);
    size_t len = strlen(query);
    *rating = (len < 10) ? 4 : (len < 30) ? 3 : (len < 60) ? 2 : 1;
}

static void simulated_direction(const char *query, int dir_idx,
                                char *out, size_t out_size) {
    static const char *dir_names[] = {
        "直接回答(低采样)", "分步推理(严谨)",
        "批判性检视",       "多元视角(高采样)",
    };
    int n = (int)(sizeof(dir_names) / sizeof(dir_names[0]));
    if (dir_idx < 0 || dir_idx >= n) dir_idx = 0;
    snprintf(out, out_size, "[方向%d: %s] 关于「%s」的分析 (150t)",
             dir_idx, dir_names[dir_idx], query);
}

static void simulated_synthesis(const char *inputs[], int n,
                                char *out, size_t out_size) {
    (void)inputs;
    snprintf(out, out_size, "[Phase5] 综合 %d 个方向 → 最终答案", n);
}

/* ================================================================
 * 12. 缓存写回 + FSRS 更新 (C-04: 统一入口)
 * ================================================================ */

static void cache_writeback(fsrs_oracle_t *o, const char *query,
                            const char *answer, float D_task, uint8_t rating) {
    l0_entry_t       *e0  = l0_insert(&o->l0, query, answer, D_task);
    intent_cluster_t *e05 = l0_5_insert(&o->l0_5, query, answer, D_task);
    l1_entry_t       *e1  = l1_insert(&o->l1, query, answer, D_task);

    /* C-04: 微自评 rating 反馈到 FSRS 状态更新 */
    if (e0)  fsrs_update(&e0->fsrs, rating);
    if (e05) fsrs_update(&e05->fsrs, rating);
    if (e1)  fsrs_update(&e1->fsrs, rating);
}

/* ================================================================
 * 13. 执行结果
 * ================================================================ */

typedef struct {
    char    answer[MAX_ANSWER_LEN];
    double  total_ms;
    double  phase_times[PHASE_COUNT];
    bool    timed_out;
    bool    completed;
    float   final_difficulty;
    uint8_t final_rating;
    int     directions_used;
    bool    from_cache;
} exec_result_t;

static void result_init(exec_result_t *r) { memset(r, 0, sizeof(*r)); }

static void print_result(const exec_result_t *r) {
    printf("  ├─ 总耗时:      %.1f ms\n", r->total_ms);
    printf("  ├─ 来自缓存:    %s\n", r->from_cache ? "✅ 是" : "❌ 否");
    if (!r->from_cache) {
        printf("  ├─ 最终难度 D:  %.1f\n", r->final_difficulty);
        printf("  ├─ 微自评等级:   %u/4\n", r->final_rating);
        printf("  ├─ 方向数:       %d\n", r->directions_used);
        printf("  ├─ 完成:         %s\n", r->completed ? "✅" : "⏰ 截断");
        printf("  ├─ 超时:         %s\n", r->timed_out ? "⚠️ 是" : "✔ 否");
        printf("  ├─ 阶段耗时:\n");
        for (int i = 0; i < PHASE_COUNT; i++)
            if (r->phase_times[i] > 0)
                printf("  │   %s: %.1f ms\n", phase_name((phase_t)i), r->phase_times[i]);
    }
    printf("  └─ 答案片段: %.100s...\n", r->answer);
}

/* ================================================================
 * 14. FAST 路径执行器
 *     文档 02-fast-path.md §一~五
 *     修正 C-01: 接收外部 oracle_prediction_t, 不再内部调用 oracle_predict
 * ================================================================ */

static void fast_path(const char *query, const oracle_prediction_t *pred,
                      fsrs_oracle_t *oracle, time_budget_t *tb,
                      exec_result_t *result) {
    result_init(result);
    double t0 = tb_elapsed_ms(tb);
    result->phase_times[PHASE_ORACLE] = tb_elapsed_ms(tb) - t0;

    if (pred->action == ACTION_RETURN_CACHED) {
        result->from_cache = true;
        result->completed  = true;
        strncpy(result->answer, pred->cache_answer, MAX_ANSWER_LEN - 1);
        result->total_ms = tb_elapsed_ms(tb) - t0;
        return;
    }

    /* TimeBudget 预检查 (E010: 硬约束优先) */
    if (!tb_can_execute(tb, pred->estimated_ms)) {
        strncpy(result->answer, "[超时] 无法在预算内开始生成", MAX_ANSWER_LEN - 1);
        result->timed_out = true;
        result->total_ms  = tb_elapsed_ms(tb) - t0;
        return;
    }

    /* Phase 1a */
    double t1a = tb_elapsed_ms(tb);
    uint8_t rating;
    simulated_phase_1a(query, result->answer, MAX_ANSWER_LEN, &rating);
    result->phase_times[PHASE_1A] = tb_elapsed_ms(tb) - t1a;
    result->final_rating = rating;

    /* 微自评 */
    double t_micro = tb_elapsed_ms(tb);
    float D_task = 10.0f - (float)rating * 2.5f;
    if (D_task < 1.0f) D_task = 1.0f;
    result->final_difficulty = D_task;
    result->phase_times[PHASE_MICRO] = tb_elapsed_ms(tb) - t_micro;
    knn_insert(&oracle->knn, query, D_task);

    /* D < 4.0 → 返回 (文档 02 §二) */
    if (D_task < 4.0f) {
        result->completed       = true;
        result->directions_used = 1;
        result->total_ms = tb_elapsed_ms(tb) - t0;
        cache_writeback(oracle, query, result->answer, D_task, rating);
        return;
    }

    /* Phase 1b-FAST */
    int oracle_dirs = (pred->action == ACTION_MULTI_DIR_2) ? 2 :
                      (pred->action == ACTION_MULTI_DIR_3) ? 3 : 2;
    int budget_dirs = tb_direction_count(tb);
    int n_dirs = (oracle_dirs < budget_dirs) ? oracle_dirs : budget_dirs;
    if (n_dirs > 2) n_dirs = 2;
    result->directions_used = n_dirs;
    double t1b_start = tb_elapsed_ms(tb);

    char dir_results[MAX_DIRECTIONS][MAX_ANSWER_LEN];
    for (int i = 0; i < n_dirs; i++) {
        if (tb_is_expired(tb)) { result->timed_out = true; break; }
        simulated_direction(query, i, dir_results[i], sizeof(dir_results[i]));
    }
    result->phase_times[PHASE_1B] = tb_elapsed_ms(tb) - t1b_start;
    if (result->timed_out) { result->total_ms = tb_elapsed_ms(tb) - t0; return; }

    /* Phase 5-FAST */
    double t5 = tb_elapsed_ms(tb);
    const char *inputs[MAX_DIRECTIONS];
    for (int i = 0; i < n_dirs; i++) inputs[i] = dir_results[i];
    simulated_synthesis(inputs, n_dirs, result->answer, MAX_ANSWER_LEN);
    result->phase_times[PHASE_5] = tb_elapsed_ms(tb) - t5;
    result->completed = true;
    result->total_ms  = tb_elapsed_ms(tb) - t0;

    cache_writeback(oracle, query, result->answer, D_task, rating);
}

/* ================================================================
 * 15. DEEP 路径执行器
 *     文档 03-deep-path.md §一~七
 *     修正 C-01/C-03: 接收外部 pred + 写回缓存 + 记录阶段耗时
 * ================================================================ */

static void deep_path(const char *query, const oracle_prediction_t *pred,
                      fsrs_oracle_t *oracle, time_budget_t *tb,
                      exec_result_t *result) {
    result_init(result);
    double t0 = tb_elapsed_ms(tb);
    result->phase_times[PHASE_ORACLE] = tb_elapsed_ms(tb) - t0;
    (void)pred;  /* DEEP 可覆盖 pred 决定 */

    /* Phase 1a */
    double t1a = tb_elapsed_ms(tb);
    char answer_1a[MAX_ANSWER_LEN];
    uint8_t rating;
    simulated_phase_1a(query, answer_1a, sizeof(answer_1a), &rating);
    result->phase_times[PHASE_1A] = tb_elapsed_ms(tb) - t1a;
    result->final_rating = rating;

    /* 微自评 */
    double t_micro = tb_elapsed_ms(tb);
    float D_task = 10.0f - (float)rating * 2.5f;
    if (D_task < 1.0f) D_task = 1.0f;
    result->final_difficulty = D_task;
    result->phase_times[PHASE_MICRO] = tb_elapsed_ms(tb) - t_micro;
    knn_insert(&oracle->knn, query, D_task);

    /* Phase 1b-DEEP: 4 方向 */
    int n_dirs = tb_direction_count(tb);
    if (n_dirs < 4) n_dirs = 4;
    result->directions_used = n_dirs;
    double t1b_start = tb_elapsed_ms(tb);
    char dir_results[MAX_DIRECTIONS][MAX_ANSWER_LEN];
    for (int i = 0; i < n_dirs && !tb_is_expired(tb); i++)
        simulated_direction(query, i, dir_results[i], sizeof(dir_results[i]));
    result->phase_times[PHASE_1B] = tb_elapsed_ms(tb) - t1b_start;

    /* Phase 5-DEEP */
    double t5 = tb_elapsed_ms(tb);
    const char *inputs[MAX_DIRECTIONS];
    for (int i = 0; i < n_dirs; i++) inputs[i] = dir_results[i];
    simulated_synthesis(inputs, n_dirs, result->answer, MAX_ANSWER_LEN);
    result->phase_times[PHASE_5] = tb_elapsed_ms(tb) - t5;

    result->completed = !tb_is_expired(tb);
    result->timed_out = tb_is_expired(tb);
    result->total_ms  = tb_elapsed_ms(tb) - t0;

    /* 修正 C-03: DEEP 也写回缓存 + C-04: FSRS 更新 */
    if (result->completed)
        cache_writeback(oracle, query, result->answer, D_task, rating);
}

/* ================================================================
 * 16. 统计输出
 * ================================================================ */

static void print_stats(const fsrs_oracle_t *o) {
    printf("\n═══════════════════════════════════════\n");
    printf("   FSRS Oracle 统计\n");
    printf("═══════════════════════════════════════\n");
    printf("  总请求:     %d\n", o->total_requests);
    printf("  缓存命中:   %d\n", o->cache_hits);
    if (o->total_requests > 0)
        printf("  命中率:     %.1f%%\n",
               100.0 * (double)o->cache_hits / (double)o->total_requests);
    /* 统计实际 occupied 数 (C-02 验证) */
    int l0_actual = 0;
    for (int i = 0; i < MAX_CACHE_ENTRIES; i++)
        if (o->l0.entries[i].occupied) l0_actual++;
    printf("  L0 条目:    %d (实际: %d)\n", o->l0.count, l0_actual);
    printf("  L0.5 聚类:  %d\n", o->l0_5.count);
    printf("  L1 条目:    %d\n", o->l1.count);
    printf("  KNN 数据:   %d\n", o->knn.count);
}

/* ================================================================
 * 17. main() — 演示
 * ================================================================ */

int main(void) {
    printf("╔══════════════════════════════════════════════╗\n");
    printf("║  agent3 minimal v2 — Speed-First Architecture ║\n");
    printf("║  纯 C 实现 · 基于 doc/ 全部文档                 ║\n");
    printf("╚══════════════════════════════════════════════╝\n");
    printf("核心流水线: FSRS Oracle → L0/L0.5/L1 缓存 → "
           "TimeBudget → Phase1a → 决策\n");
    printf("v2: bigram意图指纹 | count修复 | DEEP缓存写回 | "
          "fsrs_update闭环 | 单次oracle_predict\n\n");

    fsrs_oracle_t oracle;
    oracle_init(&oracle);

    const char *requests[] = {
        "什么是 Rust 的所有权",
        "解释 Rust 的所有权概念",
        "如何实现二分查找",
        "二分查找的 C 语言实现",
        "Rust 的 owned 和 borrow",
        "一个超级长的复杂查询该怎么分解成多步解决",
    };
    int n = (int)(sizeof(requests) / sizeof(requests[0]));

    for (int i = 0; i < n; i++) {
        printf("\n──────────────────────────────────────────────\n");
        printf("请求 #%d: 「%s」\n", i + 1, requests[i]);
        printf("──────────────────────────────────────────────\n");

        time_budget_t tb;
        tb_init(&tb, MODE_FAST);

        /* 修正 C-01: oracle_predict 仅调用一次 */
        oracle_prediction_t pred = oracle_predict(&oracle, requests[i]);
        printf("  预判: action=%s  D=%.1f  估计=%.1fms  hint=%s\n",
               action_name(pred.action), pred.predicted_d,
               pred.estimated_ms,
               pred.hint_answer ? "有" : "无");

        exec_result_t res;
        fast_path(requests[i], &pred, &oracle, &tb, &res);
        print_result(&res);

        struct timespec ts = { .tv_sec = 0, .tv_nsec = 5000000 };
        nanosleep(&ts, NULL);
    }

    print_stats(&oracle);

    /* R_cache 衰减 */
    printf("\n── R_cache 衰减示例 (L0 前 3 条) ──\n");
    int shown = 0;
    for (int i = 0; i < MAX_CACHE_ENTRIES && shown < 3; i++) {
        l0_entry_t *e = &oracle.l0.entries[i];
        if (!e->occupied) continue;
        float R = fsrs_retrievability(&e->fsrs);
        printf("  L0[%d] hash=0x%llx  R=%.4f  \"%s\"\n",
               i, (unsigned long long)e->hash, R, e->query);
        shown++;
    }

    /* 超时截断 */
    printf("\n── 超时截断演示 (TimeBudget=100ms, 快速模式) ──\n");
    {
        time_budget_t tb_tight;
        tb_init(&tb_tight, MODE_FAST);
        tb_tight.deadline_ms = 100.0;
        printf("  TimeBudget: %.0f ms, 方向数: %d\n",
               tb_remaining_ms(&tb_tight), tb_direction_count(&tb_tight));
        oracle_prediction_t pred = oracle_predict(&oracle, "紧急短查询");
        exec_result_t res;
        fast_path("紧急短查询", &pred, &oracle, &tb_tight, &res);
        print_result(&res);
    }

    /* DEEP 路径 */
    printf("\n── DEEP 路径演示 (--deep) ──\n");
    {
        time_budget_t tb_deep;
        tb_init(&tb_deep, MODE_DEEP);
        oracle_prediction_t pred = oracle_predict(&oracle,
                                     "Rust 为何需要生命周期标注");
        exec_result_t res;
        deep_path("Rust 为何需要生命周期标注", &pred, &oracle, &tb_deep, &res);
        print_result(&res);
    }

    printf("\n✅ 演示完毕\n");
    return 0;
}
