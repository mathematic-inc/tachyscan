# scripts/asm.sh, rustc 1.100.1 (20ddd0171 2026-11-25), arm64, 2026-12-08
== tachyscan_asset
__RNvNtCsfOSw3gaPLSd_15tachyscan_bench3asm15tachyscan_asset:
	cmp	x1, #6
	b.ne	LBB9_7
	ldrb	w8, [x0]
	sub	w8, w8, #65
	cmp	w8, #25
	b.hi	LBB9_7
	ldrb	w8, [x0, #1]
	sub	w8, w8, #65
	cmp	w8, #25
	b.hi	LBB9_7
	ldrb	w8, [x0, #2]
	sub	w8, w8, #48
	cmp	w8, #9
	b.hi	LBB9_7
	ldrb	w8, [x0, #3]
	sub	w8, w8, #48
	cmp	w8, #9
	b.hi	LBB9_7
	ldrb	w8, [x0, #4]
	sub	w8, w8, #48
	cmp	w8, #9
	b.hi	LBB9_7
	ldrb	w8, [x0, #5]
	sub	w8, w8, #48
	cmp	w8, #10
	cset	w0, lo
	ret
LBB9_7:
	mov	w0, #0
	ret
== hand_asset
__RNvNtCsfOSw3gaPLSd_15tachyscan_bench3asm10hand_asset:
	cmp	x1, #6
	b.ne	LBB8_7
	ldrb	w8, [x0]
	sub	w8, w8, #65
	cmp	w8, #25
	b.hi	LBB8_7
	ldrb	w8, [x0, #1]
	sub	w8, w8, #65
	cmp	w8, #25
	b.hi	LBB8_7
	ldrb	w8, [x0, #2]
	sub	w8, w8, #48
	cmp	w8, #9
	b.hi	LBB8_7
	ldrb	w8, [x0, #3]
	sub	w8, w8, #48
	cmp	w8, #9
	b.hi	LBB8_7
	ldrb	w8, [x0, #4]
	sub	w8, w8, #48
	cmp	w8, #9
	b.hi	LBB8_7
	ldrb	w8, [x0, #5]
	sub	w8, w8, #48
	cmp	w8, #10
	cset	w0, lo
	ret
LBB8_7:
	mov	w0, #0
	ret
