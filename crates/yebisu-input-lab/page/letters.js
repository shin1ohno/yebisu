/* What a person sees of the letters typed: kana, pinyin and its characters,
   Hangul. Inside the lab every letter is one character of its own, so that two
   of the same kind are never taken for each other. */
const LETTERS = (() => {
const KANA = table('kya きゃ kyu きゅ kyo きょ gya ぎゃ gyu ぎゅ gyo ぎょ sha しゃ shu しゅ sho しょ sya しゃ syu しゅ syo しょ cha ちゃ chu ちゅ cho ちょ tya ちゃ tyu ちゅ tyo ちょ nya にゃ nyu にゅ nyo にょ hya ひゃ hyu ひゅ hyo ひょ bya びゃ byu びゅ byo びょ pya ぴゃ pyu ぴゅ pyo ぴょ mya みゃ myu みゅ myo みょ rya りゃ ryu りゅ ryo りょ ja じゃ ju じゅ jo じょ shi し chi ち tsu つ fa ふぁ fi ふぃ fe ふぇ fo ふぉ ka か ki き ku く ke け ko こ sa さ si し su す se せ so そ ta た ti ち tu つ te て to と na な ni に nu ぬ ne ね no の ha は hi ひ fu ふ hu ふ he へ ho ほ ma ま mi み mu む me め mo も ya や yu ゆ yo よ ra ら ri り ru る re れ ro ろ wa わ wo を nn ん ga が gi ぎ gu ぐ ge げ go ご za ざ ji じ zi じ zu ず ze ぜ zo ぞ da だ di ぢ du づ de で do ど ba ば bi び bu ぶ be べ bo ぼ pa ぱ pi ぴ pu ぷ pe ぺ po ぽ a あ i い u う e え o お');
/** One common character for each syllable, to stand for what a person picks. */
const PINYIN = table('a 啊 ai 爱 an 安 ang 昂 ao 奥 ba 八 bai 白 ban 半 bang 帮 bao 包 bei 北 ben 本 beng 崩 bi 比 bian 边 biao 表 bie 别 bin 宾 bing 冰 bo 波 bu 不 ca 擦 cai 菜 can 参 cang 藏 cao 草 ce 测 cen 岑 ceng 层 cha 茶 chai 柴 chan 产 chang 长 chao 超 che 车 chen 陈 cheng 成 chi 吃 chong 重 chou 抽 chu 出 chuan 川 chuang 窗 chui 吹 chun 春 chuo 戳 ci 次 cong 从 cou 凑 cu 粗 cuan 窜 cui 催 cun 村 cuo 错 da 大 dai 带 dan 但 dang 当 dao 到 de 的 deng 等 di 地 dian 点 diao 掉 die 跌 ding 定 diu 丢 dong 东 dou 都 du 读 duan 短 dui 对 dun 顿 duo 多 e 饿 en 恩 er 二 fa 发 fan 饭 fang 方 fei 飞 fen 分 feng 风 fo 佛 fou 否 fu 福 ga 嘎 gai 改 gan 干 gang 刚 gao 高 ge 个 gei 给 gen 跟 geng 更 gong 工 gou 狗 gu 古 gua 瓜 guai 怪 guan 关 guang 光 gui 贵 gun 滚 guo 国 ha 哈 hai 海 han 汉 hang 行 hao 好 he 和 hei 黑 hen 很 heng 横 hong 红 hou 后 hu 湖 hua 话 huai 坏 huan 欢 huang 黄 hui 会 hun 婚 huo 火 ji 机 jia 家 jian 见 jiang 江 jiao 叫 jie 姐 jin 今 jing 京 jiong 窘 jiu 九 ju 句 juan 卷 jue 觉 jun 军 ka 卡 kai 开 kan 看 kang 康 kao 考 ke 可 ken 肯 keng 坑 kong 空 kou 口 ku 苦 kua 夸 kuai 快 kuan 宽 kuang 狂 kui 亏 kun 困 kuo 扩 la 拉 lai 来 lan 蓝 lang 浪 lao 老 le 了 lei 雷 leng 冷 li 里 lia 俩 lian 连 liang 两 liao 聊 lie 列 lin 林 ling 零 liu 六 long 龙 lou 楼 lu 路 luan 乱 lun 论 luo 落 lv 绿 ma 吗 mai 买 man 慢 mang 忙 mao 猫 me 么 mei 没 men 们 meng 梦 mi 米 mian 面 miao 秒 mie 灭 min 民 ming 明 mo 摸 mou 某 mu 木 na 那 nai 奶 nan 南 nang 囊 nao 脑 ne 呢 nei 内 nen 嫩 neng 能 ni 你 nian 年 niang 娘 niao 鸟 nie 捏 nin 您 ning 宁 niu 牛 nong 农 nu 努 nuan 暖 nuo 诺 nv 女 o 哦 ou 偶 pa 怕 pai 拍 pan 盘 pang 旁 pao 跑 pei 陪 pen 喷 peng 朋 pi 皮 pian 片 piao 票 pie 撇 pin 品 ping 平 po 破 pu 普 qi 七 qia 恰 qian 前 qiang 强 qiao 桥 qie 切 qin 亲 qing 请 qiong 穷 qiu 秋 qu 去 quan 全 que 却 qun 群 ran 然 rang 让 rao 绕 re 热 ren 人 reng 扔 ri 日 rong 容 rou 肉 ru 如 ruan 软 rui 瑞 run 润 ruo 若 sa 撒 sai 赛 san 三 sang 桑 sao 扫 se 色 sen 森 sha 沙 shai 晒 shan 山 shang 上 shao 少 she 社 shei 谁 shen 什 sheng 生 shi 是 shou 手 shu 书 shua 刷 shuai 帅 shuang 双 shui 水 shun 顺 shuo 说 si 四 song 送 sou 搜 su 苏 suan 算 sui 岁 sun 孙 suo 所 ta 他 tai 太 tan 谈 tang 汤 tao 桃 te 特 teng 疼 ti 题 tian 天 tiao 条 tie 铁 ting 听 tong 同 tou 头 tu 图 tuan 团 tui 推 tun 吞 tuo 脱 wa 挖 wai 外 wan 万 wang 王 wei 为 wen 文 weng 翁 wo 我 wu 五 xi 西 xia 下 xian 先 xiang 想 xiao 小 xie 谢 xin 心 xing 星 xiong 熊 xiu 休 xu 需 xuan 选 xue 学 xun 寻 ya 呀 yan 言 yang 羊 yao 要 ye 也 yi 一 yin 因 ying 英 yong 用 you 有 yu 语 yuan 元 yue 月 yun 云 za 杂 zai 在 zan 赞 zang 脏 zao 早 ze 则 zen 怎 zeng 增 zha 炸 zhai 宅 zhan 站 zhang 张 zhao 找 zhe 这 zhen 真 zheng 正 zhi 只 zhong 中 zhou 周 zhu 住 zhua 抓 zhuan 专 zhuang 装 zhui 追 zhun 准 zhuo 桌 zi 字 zong 总 zou 走 zu 组 zuan 钻 zui 最 zun 尊 zuo 做');
/** The two-set layout. */
const JAMO = table('r ㄱ R ㄲ s ㄴ e ㄷ E ㄸ f ㄹ a ㅁ q ㅂ Q ㅃ t ㅅ T ㅆ d ㅇ w ㅈ W ㅉ c ㅊ z ㅋ x ㅌ v ㅍ g ㅎ k ㅏ o ㅐ i ㅑ O ㅒ j ㅓ p ㅔ u ㅕ P ㅖ h ㅗ y ㅛ n ㅜ b ㅠ m ㅡ l ㅣ');
/** The standard Zhuyin keyboard. */
const ZHUYIN = table('1 ㄅ q ㄆ a ㄇ z ㄈ 2 ㄉ w ㄊ s ㄋ x ㄌ e ㄍ d ㄎ c ㄏ r ㄐ f ㄑ v ㄒ 5 ㄓ t ㄔ g ㄕ b ㄖ y ㄗ h ㄘ n ㄙ u ㄧ j ㄨ m ㄩ 8 ㄚ i ㄛ k ㄜ , ㄝ 9 ㄞ o ㄟ l ㄠ . ㄡ 0 ㄢ p ㄣ ; ㄤ / ㄥ - ㄦ 3 ˇ 4 ˋ 6 ˊ 7 ˙');
const FIRST = [...'ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ'];
const VOWEL = [...'ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ'];
const LAST = ['', ...'ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ'];
const PAIRS = table('ㅗㅏ ㅘ ㅗㅐ ㅙ ㅗㅣ ㅚ ㅜㅓ ㅝ ㅜㅔ ㅞ ㅜㅣ ㅟ ㅡㅣ ㅢ ㄱㅅ ㄳ ㄴㅈ ㄵ ㄴㅎ ㄶ ㄹㄱ ㄺ ㄹㅁ ㄻ ㄹㅂ ㄼ ㄹㅅ ㄽ ㄹㅌ ㄾ ㄹㅍ ㄿ ㄹㅎ ㅀ ㅂㅅ ㅄ');

function table(text) {
  const words = text.split(' ');
  return new Map(words.filter((_, at) => at % 2 === 0).map((key, at) => [key, words[at * 2 + 1]]));
}

// Every letter has a private code of its own here. The core tells Korean and
// Zhuyin by the letters themselves, so in the lab these have other codes: for
// Korean the few that make a syllable in pairs (src/letters.rs), for Zhuyin its
// own but the four that the lab uses as names.
const range = (first, last) => Array.from({length: last - first + 1}, (_, at) => String.fromCharCode(first + at));
const CODES = range(0xe000, 0xf6ff);
const IN_LAB = {ko: range(0xb9c8, 0xba17), zhuyin: [...range(0x3109, 0x312f), ...range(0x31a0, 0x31bf)]};
const typed = new Map();
const chosen = new Set();
const names = new Map();
let count = 0;

/** A code of its own for a letter that `source` works on, in the `word`th
    word. */
const encode = (source, char, word) => {
  const code = CODES[count % CODES.length];
  const lab = IN_LAB[source]?.[count % IN_LAB[source].length] ?? code;
  count++;
  typed.set(code, {source, char: source === 'ko' && !JAMO.has(char) ? char.toLowerCase() : char, word, lab});
  return code;
};
/** `code` as the lab gets it, and what the lab says with the codes of here. */
const give = (code) => {
  const lab = typed.get(code)?.lab ?? code;
  names.set(lab, code);
  return lab;
};
const take = (text) => text.replace(/[\uB9C8-\uBA17\u3109-\u312F\u31A0-\u31BF]/g, (lab) => names.get(lab) ?? lab);
const plain = (code) => typed.get(code)?.char ?? code;
const label = (code) => {
  const {source, char} = typed.get(code) ?? {char: code};
  return char === ' ' ? '␣' : ({ko: JAMO, zhuyin: ZHUYIN}[source]?.get(char) ?? char);
};
/** What stands on a key beside the letter when `source` is on. */
const cap = (source, char) => ({ko: JAMO, zhuyin: ZHUYIN}[source]?.get(char));
const isKorean = (code) => typed.get(code)?.source === 'ko';

/** Cuts `text` into the longest entries of `words`; other letters stay. */
const longest = (text, words, other) => {
  let out = '';
  while (text) {
    let size = Math.min(6, text.length);
    while (size && !words.has(text.slice(0, size))) size--;
    if (size) out += words.get(text.slice(0, size));
    else out += other(text);
    text = text.slice(size || 1);
  }
  return out;
};
const kana = (text, done) => longest(text.replace(/n?n(?=n[aiueoy])/g, 'ん'), KANA, (rest) => {
  if (/^n([^aiueoyn]|$)/.test(rest) && (rest.length > 1 || done)) return 'ん';
  return /^([b-df-hj-mp-tv-z])\1/.test(rest) ? 'っ' : rest[0];
});
/** Syllables with the number of letters in each. */
const hangul = (jamo) => {
  const out = [];
  const vowel = (at) => VOWEL.includes(jamo[at]);
  for (let at = 0; at < jamo.length;) {
    const start = at;
    const first = vowel(at) ? '' : jamo[at++];
    let middle = '';
    let last = '';
    if (vowel(at)) {
      middle = jamo[at++];
      const both = PAIRS.get(middle + jamo[at]);
      if (both && vowel(at)) { middle = both; at++; }
      if (first && jamo[at] && !vowel(at) && LAST.includes(jamo[at]) && !vowel(at + 1)) {
        last = jamo[at++];
        const two = PAIRS.get(last + jamo[at]);
        if (two && !vowel(at + 1)) { last = two; at++; }
      }
    }
    const whole = first && middle;
    const code = 0xac00 + (FIRST.indexOf(first) * 21 + VOWEL.indexOf(middle)) * 28 + LAST.indexOf(last);
    out.push([whole ? String.fromCharCode(code) : first + middle, at - start]);
  }
  return out;
};

/** What an accent and the next letter make: one letter if there is one
    (docs/uikit-facts.md F33). */
const accented = (char) => {
  const both = `${char}\u0302`.normalize('NFC');
  return [...both].length === 1 ? both : `^${char}`;
};
/** `text` and the `tail` still being typed, as pieces to draw. A syllable
    that the tail is part of is drawn with it. `raw` letters are drawn as they
    are, and those in `accents` with the accent before them. */
const show = (text, tail = '', {raw = new Set(), accents = new Set()} = {}) => {
  const all = [...text + tail];
  const edge = [...text].length;
  const pieces = [];
  const add = (drawn, end) => {
    const last = pieces.at(-1);
    const open = end > edge;
    if (last && last.open === open) last.text += drawn;
    else pieces.push({text: drawn, open});
  };
  for (let at = 0; at < all.length;) {
    const one = raw.has(all[at]) ? undefined : typed.get(all[at]);
    let end = at + 1;
    if (all[at] === '^' && accents.has(all[end])) {
      add(accented(plain(all[end])), end + 1);
      at += 2;
      continue;
    }
    const goes = (other) => one && other?.word === one.word && other.source === one.source;
    while (end < all.length && goes(typed.get(all[end])) && (one.source === 'ko' || end !== edge)) end++;
    const run = all.slice(at, end).map(plain).join('');
    if (one?.source === 'ko') {
      let from = at;
      for (const [drawn, size] of hangul([...run].map((char) => JAMO.get(char) ?? char))) add(drawn, from += size);
    } else if (one?.source === 'ja') add(kana(run, chosen.has(one.word)), end);
    else if (one?.source === 'zhuyin') add([...run].map((char) => ZHUYIN.get(char) ?? char).join(''), end);
    else if (one?.source === 'zh' && chosen.has(one.word)) add(longest(run, PINYIN, (rest) => rest[0]), end);
    else add(run, end);
    at = end;
  }
  return pieces;
};
/** The person took what the input source offers for the word. */
const choose = (word) => chosen.add(word);
return {encode, give, take, plain, label, cap, isKorean, show, choose};
})();
