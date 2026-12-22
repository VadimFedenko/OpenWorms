// SPDX-License-Identifier: 0BSD
//! Sprite codes in the state stream across logic versions.
//! Only the listed slots are sprites. Other actions reuse them for numeric parameters.

const ALTERNATE: u32 = 0x0080_0000;
const SHARED_FLAGS: u32 = 0x000d_0000;

#[derive(Clone, Copy)]
pub(crate) enum SpriteCodec {
    Raw,
    Encode,
    Decode,
    EncodeAnimation,
    DecodeAnimation,
}

impl SpriteCodec {
    pub(crate) fn encode(logic: i32) -> Self {
        if logic < -1 { Self::Encode } else { Self::Raw }
    }
    pub(crate) fn decode(logic: i32) -> Self {
        if logic < -1 { Self::Decode } else { Self::Raw }
    }

    pub(crate) fn animation_encoder(logic: i32) -> Self {
        if crate::init::uses_legacy_animation_ids(logic) {
            Self::EncodeAnimation
        } else {
            Self::encode(logic)
        }
    }
    pub(crate) fn animation_decoder(logic: i32) -> Self {
        if crate::init::uses_legacy_animation_ids(logic) {
            Self::DecodeAnimation
        } else {
            Self::decode(logic)
        }
    }

    pub(crate) fn strike(
        self,
        mut header: [i32; 7],
        mut launch_words: [i32; 94],
    ) -> ([i32; 7], [i32; 94]) {
        header[1] = self.convert(header[1]);
        if header[6] == 2 {
            self.launcher(&mut launch_words);
        }
        (header, launch_words)
    }

    pub(crate) fn dragon_ball(self, mut words: [i32; 7]) -> [i32; 7] {
        self.slot(&mut words, 2);
        words
    }

    pub(crate) fn gas_charge(self, mut words: [i32; 4]) -> [i32; 4] {
        self.range(&mut words[..2]);
        words
    }

    pub(crate) fn convert(self, code: i32) -> i32 {
        let bits = code.cast_unsigned();
        let [lo, hi, ..] = bits.to_le_bytes();
        let index = usize::from(u16::from_le_bytes([lo, hi]));
        let shared = bits & SHARED_FLAGS;
        let result = match self {
            Self::Raw => return code,
            // Logic 33–42 exchanges two adjacent groups of 65 and 13 animation IDs.
            Self::EncodeAnimation => {
                return match index {
                    0..620 => code,
                    620..685 => code + 13,
                    _ => code - 65,
                };
            }
            Self::DecodeAnimation => {
                return match index {
                    0..620 => code,
                    620..633 => code + 65,
                    _ => code - 13,
                };
            }
            Self::Encode => {
                let table: &[u16] = if bits & ALTERNATE == 0 {
                    &STANDARD
                } else {
                    &ALTERNATE_IDS
                };
                let Some(&id) = table.get(index) else {
                    return 0;
                };
                if bits & ALTERNATE != 0 && id == 0 {
                    return 0;
                }
                u32::from(id) | shared | ((bits & 0x0030_0000) << 3) | ((bits & 0x0040_0000) << 4)
            }
            Self::Decode => {
                let Some(&id) = RUNTIME.get(index) else {
                    return 0;
                };
                id | shared | ((bits & 0x0180_0000) >> 3) | ((bits & 0x0400_0000) >> 4)
            }
        };
        result.cast_signed()
    }

    pub(crate) fn shot(self, words: &mut [i32]) {
        self.slot(words, 6);
        self.slot(words, 8);
        match words[23] {
            1 => {
                self.slot(words, 25);
                self.slot(words, 27);
            }
            3 => self.range(&mut words[37..40]),
            4 => self.range(&mut words[27..31]),
            _ => {}
        }
    }

    fn slot(self, words: &mut [i32], index: usize) {
        words[index] = self.convert(words[index]);
    }

    fn range(self, words: &mut [i32]) {
        for code in words {
            *code = self.convert(*code);
        }
    }

    pub(crate) fn launcher(self, words: &mut [i32]) {
        self.shot(&mut words[3..45]);
        if matches!(words[45], 1 | 3) {
            self.shot(&mut words[52..94]);
        }
    }
}

// Build the inverse from the two disjoint banks. Unassigned wire codes map to zero.
// Both bank lengths are below 65536. Integer From is not const here.
#[allow(clippy::as_conversions)]
const RUNTIME: [u32; 849] = {
    let mut ids = [0; 849];
    let mut index = 0;
    while index < STANDARD.len() {
        ids[STANDARD[index] as usize] = index as u32;
        index += 1;
    }
    index = 0;
    while index < ALTERNATE_IDS.len() {
        let id = ALTERNATE_IDS[index];
        if id != 0 {
            ids[id as usize] = ALTERNATE | index as u32;
        }
        index += 1;
    }
    ids
};

const STANDARD: [u16; 685] = [
    0, 5, 772, 773, 774, 775, 776, 777, 778, 779, 780, 781, 782, 783, 750, 751, 752, 753, 754, 755,
    784, 785, 786, 787, 788, 789, 790, 791, 792, 793, 794, 795, 796, 797, 798, 799, 800, 801, 802,
    803, 804, 805, 806, 807, 808, 637, 642, 638, 639, 643, 653, 662, 657, 658, 659, 664, 654, 656,
    647, 648, 649, 682, 685, 686, 683, 636, 640, 641, 646, 645, 6, 680, 651, 652, 668, 669, 670,
    671, 665, 677, 678, 679, 644, 676, 756, 757, 672, 673, 674, 675, 681, 684, 594, 595, 596, 597,
    598, 599, 600, 601, 602, 603, 593, 607, 608, 609, 4, 604, 605, 606, 610, 611, 612, 613, 823,
    824, 827, 828, 829, 830, 761, 762, 763, 764, 765, 766, 767, 768, 769, 770, 809, 810, 811, 812,
    813, 814, 815, 32, 33, 34, 125, 126, 127, 122, 123, 124, 16, 17, 18, 13, 14, 15, 625, 626, 632,
    633, 634, 635, 621, 622, 623, 624, 617, 616, 614, 615, 620, 50, 51, 52, 53, 54, 55, 618, 619,
    628, 629, 630, 631, 41, 42, 43, 44, 45, 46, 35, 36, 37, 38, 39, 40, 58, 59, 60, 61, 62, 63, 64,
    65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 100, 101, 102,
    137, 138, 139, 140, 141, 85, 86, 87, 88, 89, 90, 94, 95, 96, 91, 92, 93, 97, 98, 99, 103, 311,
    312, 313, 320, 321, 322, 326, 327, 328, 332, 333, 334, 338, 339, 340, 344, 345, 346, 350, 351,
    352, 356, 357, 358, 365, 366, 367, 19, 20, 21, 26, 27, 28, 29, 30, 31, 24, 25, 429, 430, 431,
    433, 434, 435, 436, 128, 129, 130, 131, 132, 569, 570, 571, 563, 564, 565, 566, 567, 568, 47,
    48, 49, 116, 117, 118, 104, 105, 106, 110, 111, 112, 176, 177, 178, 185, 186, 187, 203, 204,
    205, 212, 213, 214, 221, 222, 223, 227, 228, 229, 233, 234, 235, 239, 240, 241, 251, 252, 253,
    263, 264, 265, 269, 270, 271, 281, 282, 283, 287, 288, 289, 293, 294, 295, 299, 300, 301, 154,
    155, 156, 157, 305, 306, 307, 371, 372, 373, 374, 375, 376, 133, 134, 135, 136, 142, 143, 144,
    419, 420, 421, 422, 423, 424, 425, 426, 427, 428, 257, 258, 259, 353, 354, 355, 362, 363, 364,
    404, 405, 406, 407, 408, 409, 410, 411, 412, 413, 414, 415, 401, 402, 403, 380, 381, 382, 383,
    384, 385, 389, 390, 391, 392, 393, 394, 398, 399, 400, 148, 149, 150, 161, 162, 163, 170, 171,
    172, 440, 441, 442, 449, 450, 451, 458, 459, 460, 467, 468, 469, 308, 309, 310, 317, 318, 319,
    323, 324, 325, 329, 330, 331, 335, 336, 337, 341, 342, 343, 347, 348, 349, 575, 576, 577, 578,
    579, 580, 572, 573, 574, 581, 582, 583, 584, 476, 477, 478, 485, 486, 487, 491, 492, 493, 503,
    504, 505, 530, 531, 532, 545, 546, 547, 518, 519, 520, 548, 549, 550, 10, 831, 22, 23, 56, 57,
    432, 560, 561, 562, 533, 534, 535, 164, 165, 166, 167, 168, 169, 443, 444, 445, 452, 453, 454,
    461, 462, 463, 470, 471, 472, 479, 480, 481, 482, 483, 484, 506, 507, 508, 509, 510, 511, 512,
    513, 514, 536, 537, 538, 539, 540, 541, 521, 522, 523, 524, 525, 526, 494, 495, 496, 497, 498,
    499, 551, 552, 553, 554, 555, 556, 151, 152, 153, 182, 183, 184, 200, 201, 202, 209, 210, 211,
    218, 219, 220, 145, 146, 147, 759, 760, 837, 838, 839, 840, 841, 842, 843, 844, 845, 846, 847,
    848, 836, 816, 817, 818, 819, 820, 821, 822, 7, 8, 9, 771, 1, 2, 3, 832, 833, 834, 835, 12,
    688, 689, 690, 691, 692, 693, 695, 696, 697, 698, 699, 694, 11, 687, 715, 712, 713, 714, 721,
    725, 729, 730, 731, 717, 711, 705, 744, 745, 746, 747, 743, 716, 703, 701, 704, 702, 700, 707,
    708, 709, 710, 734, 736, 728, 726, 719, 720, 748, 749, 739, 740, 741, 742, 737, 723, 724, 718,
];
const ALTERNATE_IDS: [u16; 506] = {
    let mut ids = [0; 506];
    let mut i = 0;
    while i < ALTERNATE_PAIRS.len() {
        let (index, code) = ALTERNATE_PAIRS[i];
        ids[index] = code;
        i += 1;
    }
    ids
};
const ALTERNATE_PAIRS: [(usize, u16); 120] = [
    (304, 119),
    (305, 120),
    (306, 121),
    (307, 107),
    (308, 108),
    (309, 109),
    (310, 113),
    (311, 114),
    (312, 115),
    (313, 179),
    (314, 180),
    (315, 181),
    (316, 188),
    (317, 189),
    (318, 190),
    (319, 206),
    (320, 207),
    (321, 208),
    (325, 224),
    (326, 225),
    (327, 226),
    (328, 230),
    (329, 231),
    (330, 232),
    (331, 236),
    (332, 237),
    (333, 238),
    (334, 242),
    (335, 243),
    (336, 244),
    (337, 254),
    (338, 255),
    (339, 256),
    (340, 266),
    (341, 267),
    (342, 268),
    (343, 272),
    (344, 273),
    (345, 274),
    (346, 284),
    (347, 285),
    (348, 286),
    (349, 290),
    (350, 291),
    (351, 292),
    (352, 296),
    (353, 297),
    (354, 298),
    (355, 302),
    (356, 303),
    (357, 304),
    (358, 158),
    (359, 159),
    (360, 160),
    (362, 377),
    (363, 378),
    (364, 379),
    (388, 260),
    (389, 261),
    (390, 262),
    (391, 359),
    (392, 360),
    (393, 361),
    (394, 368),
    (395, 369),
    (396, 370),
    (397, 416),
    (398, 417),
    (399, 418),
    (409, 437),
    (410, 438),
    (411, 439),
    (412, 386),
    (413, 387),
    (414, 388),
    (418, 395),
    (419, 396),
    (420, 397),
    (430, 173),
    (431, 174),
    (432, 175),
    (436, 446),
    (437, 447),
    (438, 448),
    (439, 455),
    (440, 456),
    (441, 457),
    (448, 314),
    (449, 315),
    (450, 316),
    (475, 585),
    (476, 586),
    (477, 587),
    (482, 488),
    (483, 489),
    (484, 490),
    (491, 515),
    (492, 516),
    (493, 517),
    (500, 527),
    (501, 528),
    (502, 529),
    (503, 557),
    (504, 558),
    (505, 559),
    (442, 464),
    (443, 465),
    (444, 466),
    (445, 473),
    (446, 474),
    (447, 475),
    (488, 500),
    (489, 501),
    (490, 502),
    (322, 215),
    (323, 216),
    (324, 217),
    (494, 542),
    (495, 543),
    (496, 544),
];
