/* SPDX-License-Identifier: GPL-3.0-only */
/* Copyright (C) 2026 Anthony Hofmeister */

INCLUDE link.x
ASSERT(ORIGIN(FLASH) + LENGTH(FLASH) == 0x0800FC00, "MK2 settings overlap");
