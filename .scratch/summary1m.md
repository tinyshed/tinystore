## Builds

| backend | documents | source MiB | store MiB | docs MiB | idx_data MiB | build s | frequent terms | frequent s | build HWM MiB |
|---------|-----------|------------|-----------|----------|--------------|---------|----------------|------------|---------------|
| fts     | 1000000   | 561        | 1240      | 666      | 511          | 96      | 1793           | 1.6        | 727           |
| tantivy | 1000000   | 561        | 706       | 0        | 0            | 58      |                |            | 1779          |

## Queries, 600 questions

| backend | plan      | cut  | p50 ms       | p99 ms         | hydrated p50 ms | hydrated p99 ms | queries/s  | nDCG@10        | Recall@10      | MRR@10         |
|---------|-----------|------|--------------|----------------|-----------------|-----------------|------------|----------------|----------------|----------------|
| fts     | or        | —    | 79.61; 74.14 | 504.73; 533.29 | 79.67; 74.21    | 504.79; 533.33  | 7; 7       | 0.4177; 0.4177 | 0.5662; 0.5662 | 0.4326; 0.4326 |
| fts     | pruned-or | 0.02 | 12.94; 13.18 | 48.11; 55.05   | 12.99; 13.23    | 48.17; 55.11    | 65; 64     | 0.4065; 0.4065 | 0.5541; 0.5541 | 0.4163; 0.4163 |
| fts     | pruned-or | 0.05 | 24.09; 23.52 | 89.97; 85.41   | 24.16; 23.59    | 90.03; 85.46    | 33; 34     | 0.4177; 0.4177 | 0.5656; 0.5656 | 0.4336; 0.4336 |
| tantivy | or        | —    | 0.32; 0.36   | 3.72; 4.28     | 0.37; 0.41      | 3.75; 4.35      | 1665; 1508 | 0.4353; 0.4353 | 0.5580; 0.5580 | 0.4760; 0.4760 |
| tantivy | pruned-or | 0.02 | 0.14; 0.14   | 0.90; 0.91     | 0.18; 0.18      | 0.92; 0.94      | 4884; 4918 | 0.4298; 0.4298 | 0.5538; 0.5538 | 0.4706; 0.4706 |
| tantivy | pruned-or | 0.05 | 0.22; 0.21   | 1.39; 1.42     | 0.25; 0.25      | 1.42; 1.47      | 2979; 3129 | 0.4370; 0.4370 | 0.5642; 0.5642 | 0.4755; 0.4755 |

## Query processes

| backend | cut  | round | open ms | RSS before open MiB | RSS at end MiB | HWM MiB |
|---------|------|-------|---------|---------------------|----------------|---------|
| fts     | 0.05 | 1     | 45      | 58                  | 64             | 68      |
| fts     | 0.02 | 1     | 37      | 59                  | 64             | 68      |
| tantivy | 0.05 | 1     | 0       | 59                  | 323            | 323     |
| tantivy | 0.02 | 1     | 0       | 59                  | 309            | 309     |
| tantivy | 0.05 | 2     | 0       | 59                  | 323            | 323     |
| tantivy | 0.02 | 2     | 0       | 58                  | 309            | 309     |
| fts     | 0.05 | 2     | 36      | 59                  | 64             | 68      |
| fts     | 0.02 | 2     | 39      | 58                  | 64             | 68      |

## Sets

| backend | round | one set p50 ms | p90 ms | p99 ms | max ms | 100 sets a commit, ms each | HWM MiB |
|---------|-------|----------------|--------|--------|--------|----------------------------|---------|
| fts     | 1     | 3.25           | 3.95   | 6.63   | 9.28   | 17; 21; 19; 30; 23         | 43      |
| tantivy | 1     | 57.71          | 88.40  | 103.15 | 108.57 | 74; 65; 65; 64; 65         | 65      |
| tantivy | 2     | 57.03          | 80.59  | 84.88  | 86.80  | 83; 64; 65; 62; 63         | 67      |
| fts     | 2     | 3.48           | 4.08   | 8.86   | 8.99   | 24; 36; 32; 24; 44         | 43      |

## Files after the writes

| bytes      | path                                                                |
|------------|---------------------------------------------------------------------|
| 11456512   | /perf/out1m/mixed-1m-auto-fts/ids.txt                               |
| 1299853312 | /perf/out1m/mixed-1m-auto-fts/index.db                              |
| 159744     | /perf/out1m/mixed-1m-auto-fts/questions.json                        |
| 11456512   | /perf/out1m/mixed-1m-auto-tantivy/ids.txt                           |
| 159744     | /perf/out1m/mixed-1m-auto-tantivy/questions.json                    |
| 742703104  | /perf/out1m/mixed-1m-auto-tantivy/tantivy                           |
| 163840     | /perf/out1m/raw/mixed-1m-auto-fts-clean-exact-0.02-one-r1.jsonl     |
| 163840     | /perf/out1m/raw/mixed-1m-auto-fts-clean-exact-0.02-one-r2.jsonl     |
| 319488     | /perf/out1m/raw/mixed-1m-auto-fts-clean-exact-0.05-one-r1.jsonl     |
| 319488     | /perf/out1m/raw/mixed-1m-auto-fts-clean-exact-0.05-one-r2.jsonl     |
| 159744     | /perf/out1m/raw/mixed-1m-auto-tantivy-clean-exact-0.02-one-r1.jsonl |
| 159744     | /perf/out1m/raw/mixed-1m-auto-tantivy-clean-exact-0.02-one-r2.jsonl |
| 315392     | /perf/out1m/raw/mixed-1m-auto-tantivy-clean-exact-0.05-one-r1.jsonl |
| 315392     | /perf/out1m/raw/mixed-1m-auto-tantivy-clean-exact-0.05-one-r2.jsonl |

