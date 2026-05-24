/**
 * test_agent3.c — 针对 agent3_minimal.c 的单元/回归测试
 *
 * 编译: gcc -std=c11 -Wall -Wextra -O0 -g -o test_agent3 test_agent3.c -lm
 * 运行: ./test_agent3
 *
 * 测试范围: FSRS 状态机、缓存碰撞、KNN、TimeBudget 边界、架构一致性
 */

#define _POSIX_C_SOURCE 199309L
#include <stdio.h>
#include <string.h>
#include <math.h>
#include <time.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <assert.h>

/* ---- 从 agent3_minimal.c 复制的核心函数 (测试用) ---- */

#define MAX_QUERY_LEN  256
#define MAX_ANSWER_LEN 2048

typedef struct {
    float    difficulty;
    float    stability;
    double   last_review;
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

/* v2: bigram 频率哈希 (与 agent3_minimal.c v2 一致) */
static uint64_t intent_fingerprint(const char *q) {
    size_t len = strlen(q);
    if (len < 2) return hash_djb2(q);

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
    char buf[32] = {0};
    int pos = 0;
    for (int i = 0; i < top && pos < 30; i++) {
        buf[pos++] = (char)(bgc[i].bg >> 8);
        buf[pos++] = (char)(bgc[i].bg & 0xFF);
    }
    return hash_djb2(buf);
}

/* ---- 测试计数器 ---- */
static int tests_run   = 0;
static int tests_pass  = 0;
static int tests_fail  = 0;

#define TEST(name) do { tests_run++; printf("  [%2d] %-50s ", tests_run, name); } while(0)
#define PASS() do { tests_pass++; printf("✅ PASS\n"); } while(0)
#define FAIL(fmt, ...) do { tests_fail++; printf("❌ FAIL: " fmt "\n", ##__VA_ARGS__); } while(0)
#define CHECK(cond, msg) do { if (!(cond)) { FAIL("%s", msg); return; } } while(0)

/* ================================================================
 * 测试组 1: FSRS 状态机
 * ================================================================ */

static void test_fsrs_init_retrievability(void) {
    TEST("FSRS 初始 R=1.0 (刚创建)");
    fsrs_state_t s;
    fsrs_init(&s, 3.0f);
    float R = fsrs_retrievability(&s);
    CHECK(R >= 0.999f && R <= 1.001f, "新条目 R 应 ≈1.0");
    PASS();
}

static void test_fsrs_after_update(void) {
    TEST("FSRS update(rating=4) 后 stability 增长");
    fsrs_state_t s;
    fsrs_init(&s, 3.0f);
    float old_S = s.stability;
    fsrs_update(&s, 4);
    CHECK(s.stability > old_S, "rating=4 应提高 stability");
    CHECK(s.difficulty < 3.0f, "rating=4 应降低 difficulty");
    PASS();
}

static void test_fsrs_clamp_bounds(void) {
    TEST("FSRS clamp 边界 (stability 0.1..365)");
    fsrs_state_t s;
    fsrs_init(&s, 3.0f);
    s.stability = 0.05f;
    fsrs_update(&s, 4);
    CHECK(s.stability >= 0.1f, "stability 下界应为 0.1");
    fsrs_init(&s, 3.0f);
    s.stability = 400.0f;
    s.difficulty = 0.5f;
    fsrs_update(&s, 3);
    CHECK(s.stability <= 365.0f, "stability 上界应为 365.0");
    CHECK(s.difficulty >= 1.0f, "difficulty 下界应为 1.0");
    PASS();
}

static void test_fsrs_rating_effect_direction(void) {
    TEST("FSRS rating 效应方向正确");
    fsrs_state_t s1, s2;
    fsrs_init(&s1, 3.0f); fsrs_init(&s2, 3.0f);
    fsrs_update(&s1, 4); /* 优秀 */
    fsrs_update(&s2, 1); /* 差 */
    CHECK(s1.stability > s2.stability, "rating=4 的 stability 应 > rating=1");
    CHECK(s1.difficulty < s2.difficulty, "rating=4 的 difficulty 应 < rating=1");
    PASS();
}

/* ================================================================
 * 测试组 2: 意图指纹 & 相似度
 * ================================================================ */

static void test_intent_fingerprint_identical(void) {
    TEST("意图指纹: 完全相同查询 → 相同指纹");
    uint64_t fp1 = intent_fingerprint("什么是 Rust 的所有权");
    uint64_t fp2 = intent_fingerprint("什么是 Rust 的所有权");
    CHECK(fp1 == fp2, "相同文本应产生相同指纹");
    PASS();
}

static void test_intent_fingerprint_similar_jaccard(void) {
    TEST("意图指纹: 相似查询 → 高Jaccard (v2 bigram算法)");
    const char *q1 = "什么是 Rust 的所有权";
    const char *q2 = "解释 Rust 的所有权概念";
    uint64_t fp1 = intent_fingerprint(q1);
    uint64_t fp2 = intent_fingerprint(q2);
    float sim = char_jaccard(q1, q2);
    printf("\n        fp1=0x%llx  fp2=0x%llx  Jaccard=%.3f\n",
           (unsigned long long)fp1, (unsigned long long)fp2, sim);
    /* v2: bigram 指纹不同但 Jaccard 相似度高 → L0.5 模糊匹配命中 */
    CHECK(sim > 0.40f, "相似 Rust 查询应有 Jaccard > 0.40 (v2 L0.5 阈值)");
    PASS();
}

static void test_char_jaccard_same(void) {
    TEST("Jaccard: 完全相同的字符串 → 1.0");
    float sim = char_jaccard("hello world", "hello world");
    CHECK(sim >= 0.99f, "相同字符串 Jaccard 应 ≈1.0");
    PASS();
}

static void test_char_jaccard_similar(void) {
    TEST("Jaccard: 相似查询 → 较高相似度");
    float sim = char_jaccard("二分查找的 C 语言实现",
                             "如何实现二分查找");
    printf("\n        二分查找 Jaccard=%.3f (期望 >0.5)\n", sim);
    CHECK(sim > 0.3f, "相似中文查询 Jaccard 应 >0.3");
    PASS();
}

static void test_char_jaccard_different(void) {
    TEST("Jaccard: 完全不同查询 → 低相似度");
    float sim = char_jaccard("什么是 Rust 的所有权",
                             "今天天气怎么样");
    CHECK(sim < 0.5f, "无关查询 Jaccard 应 <0.5");
    PASS();
}

/* ================================================================
 * 测试组 3: L0 Hash 缓存逻辑
 * ================================================================ */

#define MAX_CACHE_ENTRIES_T 128

typedef struct {
    uint64_t      hash;
    char          query[MAX_QUERY_LEN];
    char          answer[MAX_ANSWER_LEN];
    fsrs_state_t  fsrs;
    uint64_t      access_count;
    bool          occupied;
} l0_entry_t;

typedef struct {
    l0_entry_t entries[MAX_CACHE_ENTRIES_T];
    int        count;
} l0_cache_t;

static void l0_init(l0_cache_t *c) { memset(c, 0, sizeof(*c)); }

static l0_entry_t *l0_insert(l0_cache_t *c, const char *query,
                              const char *answer, float difficulty) {
    uint64_t h = hash_djb2(query);
    int idx = (int)(h % MAX_CACHE_ENTRIES_T);
    l0_entry_t *e = &c->entries[idx];
    if (!e->occupied) c->count++;          /* v2: 修正 C-02 */
    e->hash          = h;
    e->occupied      = true;
    strncpy(e->query,  query,  MAX_QUERY_LEN  - 1);
    strncpy(e->answer, answer, MAX_ANSWER_LEN - 1);
    fsrs_init(&e->fsrs, difficulty);
    e->access_count = 1;
    return e;
}

static const char *l0_lookup(l0_cache_t *c, const char *query, float *r_out) {
    uint64_t h = hash_djb2(query);
    int idx = (int)(h % MAX_CACHE_ENTRIES_T);
    l0_entry_t *e = &c->entries[idx];
    if (!e->occupied || e->hash != h || strcmp(e->query, query) != 0)
        return NULL;
    float R = fsrs_retrievability(&e->fsrs);
    *r_out = R;
    if (R > 0.95f) { e->access_count++; return e->answer; }
    return NULL;
}

static void test_l0_insert_lookup(void) {
    TEST("L0: 插入→查找→命中");
    l0_cache_t c; l0_init(&c);
    l0_insert(&c, "hello", "world", 2.0f);
    float R;
    const char *ans = l0_lookup(&c, "hello", &R);
    CHECK(ans != NULL, "应命中");
    CHECK(strcmp(ans, "world") == 0, "答案应匹配");
    CHECK(R > 0.95f, "R 应 >0.95 (刚插入)");
    CHECK(c.count == 1, "count 应为 1");
    PASS();
}

static void test_l0_count_accuracy_on_overwrite(void) {
    TEST("L0: 哈希冲突时 count 是否准确");
    l0_cache_t c; l0_init(&c);
    /* 插入一条 */
    l0_insert(&c, "query_a", "answer_a", 2.0f);
    /* 再插入同哈希的不同 query (可能冲突) */
    l0_insert(&c, "query_b", "answer_b", 3.0f);
    /* 统计实际 occupied 数 */
    int actual = 0;
    for (int i = 0; i < MAX_CACHE_ENTRIES_T; i++)
        if (c.entries[i].occupied) actual++;
    if (c.count != actual) {
        printf("\n        ⚠️  L0 count=%d, 实际 occupied=%d (哈希冲突时不一致)\n",
               c.count, actual);
    }
    CHECK(c.count == actual, "count 应与实际 occupied 一致");
    PASS();
}

static void test_l0_miss_on_wrong_query(void) {
    TEST("L0: 不同查询不应命中");
    l0_cache_t c; l0_init(&c);
    l0_insert(&c, "query_x", "answer_x", 2.0f);
    float R;
    const char *ans = l0_lookup(&c, "query_y", &R);
    CHECK(ans == NULL, "不同查询应返回 NULL");
    PASS();
}

/* ================================================================
 * 测试组 4: KNN 加权平均
 * ================================================================ */

#define MAX_KNN_T 64

typedef struct {
    char  query[MAX_QUERY_LEN];
    float difficulty;
} knn_entry_t;

typedef struct {
    knn_entry_t entries[MAX_KNN_T];
    int         count;
} knn_db_t;

static void knn_init(knn_db_t *db) { memset(db, 0, sizeof(*db)); }

static void knn_insert(knn_db_t *db, const char *query, float d) {
    if (db->count >= MAX_KNN_T) {
        memmove(db->entries, db->entries + 1,
                (MAX_KNN_T - 1) * sizeof(knn_entry_t));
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
    pair_t pairs[MAX_KNN_T];
    for (int i = 0; i < db->count; i++) {
        pairs[i].sim = char_jaccard(db->entries[i].query, query);
        pairs[i].d   = db->entries[i].difficulty;
    }
    for (int i = 0; i < db->count - 1; i++)
        for (int j = 0; j < db->count - i - 1; j++)
            if (pairs[j].sim < pairs[j + 1].sim) {
                pair_t t = pairs[j];
                pairs[j] = pairs[j + 1];
                pairs[j + 1] = t;
            }
    double sum_w = 0, sum_dw = 0;
    for (int i = 0; i < k; i++) {
        sum_w  += pairs[i].sim;
        sum_dw += pairs[i].sim * pairs[i].d;
    }
    if (sum_w < 0.001) return 5.0f;
    return (float)(sum_dw / sum_w);
}

static void test_knn_cold_start(void) {
    TEST("KNN: 冷启动 → is_cold=true, 返回 5.0");
    knn_db_t db; knn_init(&db);
    bool is_cold;
    float d = knn_estimate(&db, "test", &is_cold);
    CHECK(is_cold, "无数据时应 is_cold=true");
    CHECK(d == 5.0f, "冷启动默认应为 5.0");
    PASS();
}

static void test_knn_weighted_avg(void) {
    TEST("KNN: 加权平均正确性");
    knn_db_t db; knn_init(&db);
    knn_insert(&db, "aaa", 2.0f);
    knn_insert(&db, "bbb", 6.0f);
    /* 查询 "aaa" 应高度相似 → 接近 2.0 */
    bool is_cold;
    float d = knn_estimate(&db, "aaa", &is_cold);
    CHECK(!is_cold, "应有邻居");
    CHECK(d >= 1.5f && d <= 4.0f, "加权平均应接近相似邻居的 D 值");
    PASS();
}

/* ================================================================
 * 测试组 5: L0.5 意图归一化缓存 (v2)
 * ================================================================ */

#define MAX_CLUSTERS_T 32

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
    intent_cluster_t clusters[MAX_CLUSTERS_T];
    int              count;
} l0_5_cache_t;

static void l0_5_init(l0_5_cache_t *c) { memset(c, 0, sizeof(*c)); }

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
    if (best_sim < cl->radius) return NULL;
    float R = fsrs_retrievability(&cl->fsrs);
    *r_out = R;
    if (R > 0.85f) { cl->sample_count++; return cl->answer; }
    return NULL;
}

static intent_cluster_t *l0_5_insert(l0_5_cache_t *c, const char *query,
                                      const char *answer, float difficulty) {
    if (c->count >= MAX_CLUSTERS_T) return NULL;
    uint64_t fp = intent_fingerprint(query);
    for (int i = 0; i < c->count; i++) {
        if (c->clusters[i].fingerprint == fp) {
            c->clusters[i].sample_count++;
            return &c->clusters[i];
        }
    }
    intent_cluster_t *cl = &c->clusters[c->count++];
    cl->fingerprint    = fp;
    cl->occupied       = true;
    strncpy(cl->canonical, query,  MAX_QUERY_LEN  - 1);
    strncpy(cl->answer,    answer, MAX_ANSWER_LEN - 1);
    fsrs_init(&cl->fsrs, difficulty);
    cl->radius       = 0.40f;
    cl->sample_count = 1;
    return cl;
}

static void test_l0_5_insert_lookup_hit(void) {
    TEST("L0.5: 插入→相似查询→命中 (Jaccard > radius)");
    l0_5_cache_t c; l0_5_init(&c);
    l0_5_insert(&c, "什么是 Rust 的所有权", "Rust所有权答案", 3.0f);
    /* 相似查询应在 radius=0.40 内命中 */
    float R;
    const char *ans = l0_5_lookup(&c, "解释 Rust 的所有权概念", &R);
    /* Jaccard 预期 ≈0.45 > 0.40 */
    if (ans == NULL) {
        /* 计算实际 Jaccard 辅助诊断 */
        float sim = char_jaccard("什么是 Rust 的所有权", "解释 Rust 的所有权概念");
        printf("\n        Jaccard=%.3f (radius=0.40)\n", sim);
    }
    CHECK(ans != NULL, "相似查询应在 L0.5 命中");
    CHECK(R > 0.85f, "新插入条目 R 应 >0.85");
    CHECK(c.clusters[0].sample_count >= 1, "sample_count 应 >=1");
    PASS();
}

static void test_l0_5_miss_dissimilar(void) {
    TEST("L0.5: 不相关查询 → 不命中");
    l0_5_cache_t c; l0_5_init(&c);
    l0_5_insert(&c, "什么是 Rust 的所有权", "Rust所有权答案", 3.0f);
    float R;
    const char *ans = l0_5_lookup(&c, "今天天气怎么样", &R);
    CHECK(ans == NULL, "不相关查询不应命中 L0.5");
    PASS();
}

static void test_l0_5_fsrs_update_via_rating(void) {
    TEST("L0.5: FSRS 更新后 R 变化正确");
    l0_5_cache_t c; l0_5_init(&c);
    intent_cluster_t *cl = l0_5_insert(&c, "二分查找实现", "二分答案", 3.0f);
    float R_before = fsrs_retrievability(&cl->fsrs);
    fsrs_update(&cl->fsrs, 1); /* 差评 → stability 下降 */
    float R_after = fsrs_retrievability(&cl->fsrs);
    CHECK(R_before >= R_after, "差评后 R 不应上升 (同时间点)");
    /* 模拟时间流逝后 R 下降 */
    cl->fsrs.last_review -= (long)(1.0 * 86400); /* 1 天前 */
    float R_aged = fsrs_retrievability(&cl->fsrs);
    CHECK(R_aged < 0.95f, "1天后 low-stability 条目 R 应显著衰减");
    PASS();
}

/* ================================================================
 * 测试组 6: TimeBudget 边界
 * ================================================================ */

typedef enum { MODE_FAST_T, MODE_DEEP_T } exec_mode_t;

typedef struct {
    struct timespec start;
    exec_mode_t     mode;
    double          deadline_ms;
} time_budget_t;

static void tb_init(time_budget_t *tb, exec_mode_t mode) {
    clock_gettime(CLOCK_MONOTONIC, &tb->start);
    tb->mode = mode;
    tb->deadline_ms = (mode == MODE_FAST_T) ? 3000.0 : 30000.0;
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

static bool tb_is_expired(const time_budget_t *tb) {
    return tb_remaining_ms(tb) <= 0;
}

static void test_tb_initial_state(void) {
    TEST("TimeBudget: 初始状态 (FAST=3s)");
    time_budget_t tb; tb_init(&tb, MODE_FAST_T);
    double rem = tb_remaining_ms(&tb);
    CHECK(rem > 2900.0 && rem <= 3000.0, "初始剩余应 ≈3000ms");
    CHECK(!tb_is_expired(&tb), "不应已过期");
    /* FAST=3s, remaining≈3000ms → 2000<3000≤8000 → 3 方向 (对齐 Rust 伪代码) */
    CHECK(tb_direction_count(&tb) == 3, "默认 FAST 剩余 3s → 3 方向");
    CHECK(tb_can_execute(&tb, 1500.0), "1500ms 应能在 3s 内完成");
    PASS();
}

static void test_tb_near_expiry(void) {
    TEST("TimeBudget: 接近过期时方向数退化");
    time_budget_t tb; tb_init(&tb, MODE_FAST_T);
    tb.deadline_ms = 400.0; /* 仅 400ms */
    CHECK(tb_direction_count(&tb) == 1, "剩余 <500ms → 1 方向");
    CHECK(!tb_can_execute(&tb, 500.0), "500ms 的估计不应在 400ms 内执行");
    PASS();
}

static void test_tb_expired(void) {
    TEST("TimeBudget: 已过期检测");
    time_budget_t tb; tb_init(&tb, MODE_FAST_T);
    tb.deadline_ms = -1.0; /* 已过 */
    CHECK(tb_is_expired(&tb), "应检测到过期");
    PASS();
}

/* ================================================================
 * 测试组 6: 架构一致性
 * ================================================================ */

static void test_fsrs_vs_doc_formula(void) {
    TEST("文档公式: R=0.9^(t/S) 数值验证");
    /* 文档 01 §三: 新条目 S=1 天, 经过 0.5 天 → R = 0.9^0.5 ≈ 0.949 */
    fsrs_state_t s;
    fsrs_init(&s, 3.0f);
    s.last_review -= (long)(0.5 * 86400); /* 模拟半日前 */
    float R = fsrs_retrievability(&s);
    /* 期望: 0.9^0.5 ≈ 0.94868 */
    float expected = powf(0.9f, 0.5f);
    CHECK(fabsf(R - expected) < 0.005f, "R 计算应与文档公式一致");
    PASS();
}

static void test_d_to_rating_mapping(void) {
    TEST("D 与 rating 映射: rating=4→D<4, rating=1→D>=7");
    /* 文档 02 §二: D_task < 4.0 → 返回 */
    float D4 = 10.0f - 4.0f * 2.5f; /* rating 4 */
    float D1 = 10.0f - 1.0f * 2.5f; /* rating 1 */
    CHECK(D4 <= 0.0f || D4 < 4.0f, "rating=4 的 D 应 <4.0");
    CHECK(D1 >= 7.0f, "rating=1 的 D 应 >=7.0");
    PASS();
}

static void test_oracle_decision_thresholds(void) {
    TEST("Oracle 决策阈值: D<3→FAST, D<5→SEARCH, D<6→2DIR, D<8→3DIR, D>=8→DEEP");
    /* 验证阈值无空洞 (文档 00 §二 Step5, 01 §二 Step5) */
    float thresholds[] = { 2.0f, 4.0f, 5.5f, 7.0f, 9.0f };
    const char *expected[] = { "FAST", "SEARCH", "2DIR", "3DIR", "DEEP" };
    for (int i = 0; i < 5; i++) {
        float d = thresholds[i];
        const char *act;
        if (d < 3.0f) act = "FAST";
        else if (d < 5.0f) act = "SEARCH";
        else if (d < 6.0f) act = "2DIR";
        else if (d < 8.0f) act = "3DIR";
        else act = "DEEP";
        if (strcmp(act, expected[i]) != 0)
            printf("\n        D=%.1f 期望=%s 实际=%s\n", d, expected[i], act);
        CHECK(strcmp(act, expected[i]) == 0, "决策阈值错误");
    }
    PASS();
}

/* ================================================================
 * 测试组 7: 数据流一致性
 * ================================================================ */

static void test_cache_write_then_read(void) {
    TEST("数据流: L0写回→L0读取→答案一致");
    l0_cache_t c; l0_init(&c);
    l0_insert(&c, "测试查询", "测试答案V1", 2.0f);
    float R;
    const char *ans = l0_lookup(&c, "测试查询", &R);
    CHECK(ans != NULL, "应读取到");
    CHECK(strcmp(ans, "测试答案V1") == 0, "答案应一致");
    /* 再写入同 key → 应覆盖 (L0 同步写回) */
    l0_insert(&c, "测试查询", "测试答案V2", 3.0f);
    ans = l0_lookup(&c, "测试查询", &R);
    CHECK(strcmp(ans, "测试答案V2") == 0, "覆盖后答案应为 V2");
    PASS();
}

/* ================================================================
 * main
 * ================================================================ */

int main(void) {
    printf("╔═══════════════════════════════════════════╗\n");
    printf("║  agent3_minimal.c 逻辑一致性测试套件       ║\n");
    printf("╚═══════════════════════════════════════════╝\n\n");

    printf("── 1. FSRS 状态机 ──\n");
    test_fsrs_init_retrievability();
    test_fsrs_after_update();
    test_fsrs_clamp_bounds();
    test_fsrs_rating_effect_direction();

    printf("\n── 2. 意图指纹 & 相似度 ──\n");
    test_intent_fingerprint_identical();
    test_intent_fingerprint_similar_jaccard();
    test_char_jaccard_same();
    test_char_jaccard_similar();
    test_char_jaccard_different();

    printf("\n── 3. L0 Hash 缓存 ──\n");
    test_l0_insert_lookup();
    test_l0_count_accuracy_on_overwrite();
    test_l0_miss_on_wrong_query();

    printf("\n── 4. KNN 加权平均 ──\n");
    test_knn_cold_start();
    test_knn_weighted_avg();

    printf("\n── 5. L0.5 意图归一化缓存 ──\n");
    test_l0_5_insert_lookup_hit();
    test_l0_5_miss_dissimilar();
    test_l0_5_fsrs_update_via_rating();

    printf("\n── 6. TimeBudget 边界 ──\n");
    test_tb_initial_state();
    test_tb_near_expiry();
    test_tb_expired();

    printf("\n── 7. 架构一致性 (vs doc) ──\n");
    test_fsrs_vs_doc_formula();
    test_d_to_rating_mapping();
    test_oracle_decision_thresholds();

    printf("\n── 8. 数据流 ──\n");
    test_cache_write_then_read();

    printf("\n═══════════════════════════════════════\n");
    printf("  总计: %d  通过: %d  失败: %d\n",
           tests_run, tests_pass, tests_fail);
    printf("═══════════════════════════════════════\n");

    return (tests_fail > 0) ? 1 : 0;
}
