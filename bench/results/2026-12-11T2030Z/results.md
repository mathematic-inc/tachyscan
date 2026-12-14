### captures_config

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 5.398 ms | 5.393 ms–5.401 ms | 0.19 GB/s | 1.00× |
| tachyscan-bitset | 13.959 ms | 13.953 ms–13.969 ms | 0.08 GB/s | 2.59× |
| regex | 17.426 ms | 17.414 ms–17.442 ms | 0.06 GB/s | 3.23× |

### captures_email

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 256.8 µs | 256.5 µs–256.9 µs | 4.08 GB/s | 1.00× |
| regex | 684.7 µs | 684.4 µs–685.5 µs | 1.53 GB/s | 2.67× |
| tachyscan-bitset | 713.4 µs | 712.3 µs–731.7 µs | 1.47 GB/s | 2.78× |

### count_alternation

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 197.5 µs | 196.8 µs–198.2 µs | 5.31 GB/s | 1.00× |
| hyperscan | 213.9 µs | 213.6 µs–214.8 µs | 4.90 GB/s | 1.08× |
| regex | 326.2 µs | 326.1 µs–326.7 µs | 3.21 GB/s | 1.65× |
| aot-table | 1.525 ms | 1.525 ms–1.526 ms | 0.69 GB/s | 7.72× |
| tachyscan-bitset | 1.659 ms | 1.657 ms–1.660 ms | 0.63 GB/s | 8.40× |

### count_ascii_word

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 2.121 ms | 2.120 ms–2.123 ms | 0.49 GB/s | 1.00× |
| regex | 4.974 ms | 4.972 ms–4.989 ms | 0.21 GB/s | 2.35× |

### count_decimals

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| hyperscan | 46.3 µs | 46.3 µs–46.4 µs | 22.63 GB/s | 1.00× |
| tachyscan | 46.5 µs | 46.4 µs–46.5 µs | 22.57 GB/s | 1.00× |
| regex | 222.5 µs | 222.3 µs–222.8 µs | 4.71 GB/s | 4.80× |

### count_ing_dense

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 1.764 ms | 1.763 ms–1.765 ms | 0.59 GB/s | 1.00× |
| regex | 2.336 ms | 2.335 ms–2.339 ms | 0.45 GB/s | 1.32× |
| hyperscan | 4.656 ms | 4.653 ms–4.658 ms | 0.23 GB/s | 2.64× |

### count_ing_words

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 368.0 µs | 366.1 µs–371.5 µs | 2.85 GB/s | 1.00× |
| hyperscan | 685.3 µs | 685.1 µs–686.5 µs | 1.53 GB/s | 1.86× |
| regex | 1.424 ms | 1.423 ms–1.425 ms | 0.74 GB/s | 3.87× |

### count_json_strings

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 658.2 µs | 658.0 µs–658.6 µs | 1.59 GB/s | 1.00× |
| regex | 1.776 ms | 1.775 ms–1.777 ms | 0.59 GB/s | 2.70× |

### count_literal

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 18.0 µs | 18.0 µs–18.0 µs | 58.31 GB/s | 1.00× |
| hyperscan | 20.4 µs | 20.4 µs–20.4 µs | 51.38 GB/s | 1.13× |
| tachyscan-table | 23.5 µs | 23.5 µs–23.5 µs | 44.63 GB/s | 1.31× |
| regex | 24.9 µs | 24.9 µs–25.0 µs | 42.07 GB/s | 1.39× |
| hand-memmem | 25.3 µs | 25.2 µs–25.3 µs | 41.48 GB/s | 1.41× |
| tachyscan-bitset | 80.1 µs | 80.1 µs–80.2 µs | 13.09 GB/s | 4.46× |
| aot-table | 102.4 µs | 102.2 µs–102.6 µs | 10.24 GB/s | 5.69× |

### count_names_dates

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 147.8 µs | 147.4 µs–148.0 µs | 7.10 GB/s | 1.00× |
| tachyscan-whole | 338.8 µs | 338.7 µs–339.1 µs | 3.09 GB/s | 2.29× |
| hyperscan | 340.4 µs | 340.0 µs–340.6 µs | 3.08 GB/s | 2.30× |
| regex | 420.4 µs | 420.1 µs–420.5 µs | 2.49 GB/s | 2.84× |

### count_unicode_word

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 1.798 ms | 1.797 ms–1.799 ms | 0.58 GB/s | 1.00× |
| regex | 4.736 ms | 4.677 ms–6.145 ms | 0.22 GB/s | 2.63× |

### date_captures

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 13.5 µs | 13.5 µs–13.5 µs | 77.77 GB/s | 1.00× |
| regex | 115.6 µs | 115.5 µs–115.8 µs | 9.07 GB/s | 8.57× |
| tachyscan-bitset | 291.6 µs | 291.6 µs–291.7 µs | 3.60 GB/s | 21.63× |
| hand | 301.8 µs | 301.0 µs–303.3 µs | 3.47 GB/s | 22.38× |

### find_email

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 214.5 µs | 214.3 µs–214.7 µs | 4.89 GB/s | 1.00× |
| regex | 361.8 µs | 361.5 µs–361.9 µs | 2.90 GB/s | 1.69× |

### full_captures_dates

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 1.1 µs | 1.1 µs–1.1 µs | 281.2 M/s | 1.00× |
| safe-regex | 3.1 µs | 3.1 µs–3.1 µs | 100.3 M/s | 2.80× |
| regex | 15.7 µs | 15.7 µs–15.8 µs | 19.6 M/s | 14.37× |

### full_match_ids

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 9.1 µs | 9.1 µs–9.1 µs | 6.86 GB/s | 1.00× |
| hand | 9.4 µs | 9.4 µs–9.4 µs | 6.63 GB/s | 1.03× |
| safe-regex | 22.1 µs | 22.1 µs–22.1 µs | 2.83 GB/s | 2.42× |
| tachyscan-table | 48.2 µs | 48.2 µs–48.3 µs | 1.30 GB/s | 5.29× |
| tachyscan-bitset | 56.5 µs | 56.4 µs–56.7 µs | 1.11 GB/s | 6.20× |
| aot-table | 110.5 µs | 110.5 µs–110.6 µs | 0.57 GB/s | 12.11× |
| regex | 136.9 µs | 136.2 µs–137.5 µs | 0.46 GB/s | 15.00× |
| hyperscan | 169.7 µs | 169.7 µs–169.9 µs | 0.37 GB/s | 18.60× |

### ipv4_full_match

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 60.4 µs | 60.3 µs–60.4 µs | 2.21 GB/s | 1.00× |
| hand | 95.6 µs | 95.1 µs–96.5 µs | 1.39 GB/s | 1.58× |
| std-parse | 136.5 µs | 136.2 µs–137.1 µs | 0.98 GB/s | 2.26× |
| regex | 192.1 µs | 191.9 µs–192.5 µs | 0.69 GB/s | 3.18× |
| hyperscan | 259.7 µs | 259.6 µs–259.8 µs | 0.51 GB/s | 4.30× |

### set_lines

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 1.092 ms | 1.091 ms–1.093 ms | 0.96 GB/s | 1.00× |
| regex | 21.573 ms | 21.563 ms–21.604 ms | 0.05 GB/s | 19.76× |

### set_lines_ascii

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 1.046 ms | 1.045 ms–1.046 ms | 1.00 GB/s | 1.00× |
| hyperscan | 1.778 ms | 1.777 ms–1.778 ms | 0.59 GB/s | 1.70× |
| regex | 3.143 ms | 3.139 ms–3.151 ms | 0.33 GB/s | 3.01× |

