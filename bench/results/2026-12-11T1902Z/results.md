### captures_config

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 8.119 ms | 8.107 ms–8.144 ms | 0.13 GB/s | 1.00× |
| tachyscan-bitset | 21.309 ms | 21.300 ms–21.321 ms | 0.05 GB/s | 2.62× |
| regex | 28.384 ms | 28.380 ms–28.391 ms | 0.04 GB/s | 3.50× |

### captures_email

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 458.7 µs | 457.8 µs–460.0 µs | 2.29 GB/s | 1.00× |
| regex | 1.100 ms | 1.100 ms–1.100 ms | 0.95 GB/s | 2.40× |
| tachyscan-bitset | 1.157 ms | 1.156 ms–1.158 ms | 0.91 GB/s | 2.52× |

### count_alternation

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 283.9 µs | 283.7 µs–284.4 µs | 3.69 GB/s | 1.00× |
| regex | 509.0 µs | 508.9 µs–509.3 µs | 2.06 GB/s | 1.79× |
| hyperscan | 567.9 µs | 566.7 µs–568.4 µs | 1.85 GB/s | 2.00× |
| tachyscan-bitset | 2.633 ms | 2.633 ms–2.635 ms | 0.40 GB/s | 9.27× |
| aot-table | 2.981 ms | 2.980 ms–2.981 ms | 0.35 GB/s | 10.50× |

### count_ascii_word

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 2.685 ms | 2.685 ms–2.686 ms | 0.39 GB/s | 1.00× |
| regex | 6.926 ms | 6.924 ms–6.929 ms | 0.15 GB/s | 2.58× |

### count_decimals

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 103.3 µs | 103.3 µs–103.3 µs | 10.15 GB/s | 1.00× |
| hyperscan | 125.5 µs | 125.4 µs–125.5 µs | 8.36 GB/s | 1.21× |
| regex | 401.1 µs | 400.9 µs–401.5 µs | 2.61 GB/s | 3.88× |

### count_ing_dense

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 2.463 ms | 2.463 ms–2.463 ms | 0.43 GB/s | 1.00× |
| regex | 3.626 ms | 3.625 ms–3.627 ms | 0.29 GB/s | 1.47× |
| hyperscan | 9.677 ms | 9.674 ms–9.690 ms | 0.11 GB/s | 3.93× |

### count_ing_words

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 500.2 µs | 499.9 µs–500.4 µs | 2.10 GB/s | 1.00× |
| hyperscan | 1.368 ms | 1.368 ms–1.369 ms | 0.77 GB/s | 2.74× |
| regex | 2.221 ms | 2.220 ms–2.222 ms | 0.47 GB/s | 4.44× |

### count_json_strings

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 1.160 ms | 1.159 ms–1.161 ms | 0.90 GB/s | 1.00× |
| regex | 3.039 ms | 3.038 ms–3.039 ms | 0.35 GB/s | 2.62× |

### count_literal

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 53.6 µs | 53.6 µs–53.7 µs | 19.55 GB/s | 1.00× |
| hand-memmem | 54.7 µs | 54.7 µs–54.7 µs | 19.17 GB/s | 1.02× |
| regex | 56.6 µs | 56.5 µs–56.6 µs | 18.54 GB/s | 1.05× |
| tachyscan-table | 61.4 µs | 61.4 µs–61.4 µs | 17.08 GB/s | 1.14× |
| hyperscan | 91.9 µs | 91.8 µs–92.1 µs | 11.41 GB/s | 1.71× |
| tachyscan-bitset | 174.0 µs | 173.9 µs–174.0 µs | 6.03 GB/s | 3.24× |
| aot-table | 219.4 µs | 218.5 µs–220.0 µs | 4.78 GB/s | 4.09× |

### count_names_dates

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 295.1 µs | 294.7 µs–295.4 µs | 3.55 GB/s | 1.00× |
| tachyscan-whole | 556.7 µs | 556.2 µs–557.6 µs | 1.88 GB/s | 1.89× |
| hyperscan | 596.7 µs | 596.3 µs–597.5 µs | 1.76 GB/s | 2.02× |
| regex | 625.0 µs | 624.8 µs–625.5 µs | 1.68 GB/s | 2.12× |

### count_unicode_word

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 2.450 ms | 2.450 ms–2.451 ms | 0.43 GB/s | 1.00× |
| regex | 6.708 ms | 6.707 ms–6.710 ms | 0.16 GB/s | 2.74× |

### date_captures

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 32.3 µs | 32.3 µs–32.3 µs | 32.46 GB/s | 1.00× |
| regex | 236.6 µs | 236.6 µs–236.7 µs | 4.43 GB/s | 7.32× |
| tachyscan-bitset | 608.1 µs | 607.2 µs–608.1 µs | 1.72 GB/s | 18.82× |
| hand | 762.8 µs | 762.4 µs–763.0 µs | 1.37 GB/s | 23.61× |

### find_email

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 330.2 µs | 329.9 µs–330.4 µs | 3.18 GB/s | 1.00× |
| regex | 486.5 µs | 486.2 µs–486.8 µs | 2.16 GB/s | 1.47× |

### full_captures_dates

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 2.4 µs | 2.4 µs–2.4 µs | 130.8 M/s | 1.00× |
| safe-regex | 6.8 µs | 6.8 µs–6.8 µs | 45.0 M/s | 2.91× |
| regex | 28.3 µs | 28.2 µs–28.3 µs | 10.9 M/s | 12.01× |

### full_match_ids

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| hand | 15.4 µs | 15.3 µs–15.6 µs | 4.06 GB/s | 1.00× |
| tachyscan | 15.4 µs | 15.3 µs–15.6 µs | 4.05 GB/s | 1.00× |
| safe-regex | 23.8 µs | 23.8 µs–23.9 µs | 2.62 GB/s | 1.55× |
| tachyscan-table | 76.1 µs | 76.1 µs–76.2 µs | 0.82 GB/s | 4.94× |
| tachyscan-bitset | 89.3 µs | 88.6 µs–89.6 µs | 0.70 GB/s | 5.79× |
| aot-table | 167.1 µs | 166.9 µs–167.2 µs | 0.37 GB/s | 10.83× |
| regex | 203.4 µs | 203.3 µs–203.5 µs | 0.31 GB/s | 13.19× |
| hyperscan | 296.9 µs | 296.7 µs–297.1 µs | 0.21 GB/s | 19.25× |

### ipv4_full_match

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 98.1 µs | 97.9 µs–98.1 µs | 1.36 GB/s | 1.00× |
| hand | 159.8 µs | 159.6 µs–159.9 µs | 0.83 GB/s | 1.63× |
| std-parse | 217.3 µs | 217.1 µs–217.5 µs | 0.61 GB/s | 2.22× |
| regex | 318.7 µs | 318.4 µs–319.1 µs | 0.42 GB/s | 3.25× |
| hyperscan | 605.7 µs | 605.6 µs–605.8 µs | 0.22 GB/s | 6.18× |

### set_lines

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 1.385 ms | 1.385 ms–1.386 ms | 0.76 GB/s | 1.00× |
| regex | 36.835 ms | 36.833 ms–36.842 ms | 0.03 GB/s | 26.59× |

### set_lines_ascii

| engine | median | 95% CI | throughput | vs fastest |
|---|---:|---:|---:|---:|
| tachyscan | 1.321 ms | 1.320 ms–1.322 ms | 0.79 GB/s | 1.00× |
| hyperscan | 2.903 ms | 2.901 ms–2.905 ms | 0.36 GB/s | 2.20× |
| regex | 4.528 ms | 4.527 ms–4.530 ms | 0.23 GB/s | 3.43× |

