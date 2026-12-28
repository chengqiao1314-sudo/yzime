//! 全拼/小鹤双拼解析、模糊音展开、简拼计算。

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// 合法拼音音节表（ü 写作 v）。
const SYLLABLES: &str = "\
a ai an ang ao \
ba bai ban bang bao bei ben beng bi bian biao bie bin bing bo bu \
ca cai can cang cao ce cen ceng cha chai chan chang chao che chen cheng chi chong chou chu chua chuai chuan chuang chui chun chuo ci cong cou cu cuan cui cun cuo \
da dai dan dang dao de dei den deng di dia dian diao die ding diu dong dou du duan dui dun duo \
e ei en eng er \
fa fan fang fei fen feng fo fou fu \
ga gai gan gang gao ge gei gen geng gong gou gu gua guai guan guang gui gun guo \
ha hai han hang hao he hei hen heng hong hou hu hua huai huan huang hui hun huo \
ji jia jian jiang jiao jie jin jing jiong jiu ju juan jue jun \
ka kai kan kang kao ke ken keng kong kou ku kua kuai kuan kuang kui kun kuo \
la lai lan lang lao le lei leng li lia lian liang liao lie lin ling liu lo long lou lu luan lue lun luo lv lve \
ma mai man mang mao me mei men meng mi mian miao mie min ming miu mo mou mu \
na nai nan nang nao ne nei nen neng ni nian niang niao nie nin ning niu nong nou nu nuan nue nun nuo nv nve \
o ou \
pa pai pan pang pao pei pen peng pi pian piao pie pin ping po pou pu \
qi qia qian qiang qiao qie qin qing qiong qiu qu quan que qun \
ran rang rao re ren reng ri rong rou ru rua ruan rui run ruo \
sa sai san sang sao se sen seng sha shai shan shang shao she shei shen sheng shi shou shu shua shuai shuan shuang shui shun shuo si song sou su suan sui sun suo \
ta tai tan tang tao te teng ti tian tiao tie ting tong tou tu tuan tui tun tuo \
wa wai wan wang wei wen weng wo wu \
xi xia xian xiang xiao xie xin xing xiong xiu xu xuan xue xun \
ya yan yang yao ye yi yin ying yo yong you yu yuan yue yun \
za zai zan zang zao ze zei zen zeng zha zhai zhan zhang zhao zhe zhen zheng zhi zhong zhou zhu zhua zhuai zhuan zhuang zhui zhun zhuo zi zong zou zu zuan zui zun zuo";

const MAX_SYLLABLE_LEN: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    /// 全拼
    Pinyin,
    /// 小鹤双拼
    Xiaohe,
    /// 自然码双拼
    Ziranma,
    /// 微软双拼
    Microsoft,
    /// 搜狗双拼
    Sogou,
    /// 加加双拼
    Jiajia,
    /// 智能 ABC 双拼
    Abc,
    /// 小月双拼
    Xiaoyue,
    /// 大牛双拼
    Daniu,
    /// 形码（五笔/郑码/仓颉等）：按原始编码直接查词，不做拼音解析
    Wubi,
}

/// 命令行/配置字符串转方案（无法识别时回退全拼）。
pub fn scheme_from_arg(s: &str) -> Scheme {
    match s.trim().to_ascii_lowercase().as_str() {
        "xhsp" | "xiaohe" => Scheme::Xiaohe,
        "ziranma" => Scheme::Ziranma,
        "microsoft" => Scheme::Microsoft,
        "sogou" => Scheme::Sogou,
        "jiajia" => Scheme::Jiajia,
        "abc" => Scheme::Abc,
        "xiaoyue" => Scheme::Xiaoyue,
        "daniu" => Scheme::Daniu,
        "wubi" | "wubi98" | "wubi86" | "xiaohejm" | "zhengma" | "cangjie" | "xinshiji"
        | "xingyi" | "xiandaiwubi" | "wubihua" => Scheme::Wubi,
        _ => Scheme::Pinyin,
    }
}

/// 双拼键盘布局。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShuangpinLayout {
    Xiaohe,
    Ziranma,
    Microsoft,
    Sogou,
    Jiajia,
    Abc,
    Xiaoyue,
    Daniu,
}

impl Scheme {
    pub fn is_wubi(self) -> bool {
        matches!(self, Scheme::Wubi)
    }

    pub fn shuangpin_layout(self) -> Option<ShuangpinLayout> {
        Some(match self {
            Scheme::Xiaohe => ShuangpinLayout::Xiaohe,
            Scheme::Ziranma => ShuangpinLayout::Ziranma,
            Scheme::Microsoft => ShuangpinLayout::Microsoft,
            Scheme::Sogou => ShuangpinLayout::Sogou,
            Scheme::Jiajia => ShuangpinLayout::Jiajia,
            Scheme::Abc => ShuangpinLayout::Abc,
            Scheme::Xiaoyue => ShuangpinLayout::Xiaoyue,
            Scheme::Daniu => ShuangpinLayout::Daniu,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// 音节切分；最后一个音节可能是不完整前缀
    pub segments: Vec<String>,
    /// 最后一个音节是否完整
    pub complete: bool,
}

impl Parsed {
    /// 用于查词库的 key 前缀：音节用 `'` 连接。
    pub fn key_prefix(&self) -> String {
        self.segments.join("'")
    }

    /// 简拼：每音节首字母，用 `'` 连接。
    pub fn jp(&self) -> String {
        self.segments
            .iter()
            .filter_map(|s| s.chars().next())
            .collect::<Vec<_>>()
            .iter()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join("'")
    }

    /// 展示用：不完整音节前不加分隔。
    pub fn display(&self) -> String {
        self.key_prefix()
    }
}

fn syllable_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| SYLLABLES.split_whitespace().collect())
}

fn prefix_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut set = HashSet::new();
        for s in SYLLABLES.split_whitespace() {
            for i in 1..=s.len() {
                set.insert(&s[..i]);
            }
        }
        set
    })
}

#[inline]
pub fn is_syllable(s: &str) -> bool {
    syllable_set().contains(s)
}

#[inline]
fn is_syllable_prefix(s: &str) -> bool {
    prefix_set().contains(s)
}

/// 纯字母串的完整切分（DP，优先最长音节）。
fn segment_complete(s: &str) -> Option<Vec<String>> {
    if s.is_empty() {
        return Some(Vec::new());
    }
    if !s.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut dp: Vec<Option<Vec<String>>> = vec![None; n + 1];
    dp[n] = Some(Vec::new());
    for i in (0..n).rev() {
        let max_l = MAX_SYLLABLE_LEN.min(n - i);
        for l in (1..=max_l).rev() {
            let sub = &s[i..i + l];
            if is_syllable(sub) {
                if let Some(rest) = &dp[i + l] {
                    let mut v = Vec::with_capacity(rest.len() + 1);
                    v.push(sub.to_string());
                    v.extend(rest.iter().cloned());
                    dp[i] = Some(v);
                    break;
                }
            }
        }
    }
    dp[0].take()
}

/// 解析一个纯字母分组；允许末尾出现不完整音节（`allow_partial`）。
fn parse_group(group: &str, allow_partial: bool) -> Option<Parsed> {
    if group.is_empty() {
        return None;
    }
    if let Some(segments) = segment_complete(group) {
        return Some(Parsed {
            segments,
            complete: true,
        });
    }
    if !allow_partial {
        return None;
    }
    // 末尾为不完整音节：找到最长的可完整切分前缀，其余部分为某音节的前缀
    let n = group.len();
    for k in (0..n).rev() {
        let partial = &group[k..];
        if !is_syllable_prefix(partial) {
            continue;
        }
        if let Some(mut segments) = segment_complete(&group[..k]) {
            segments.push(partial.to_string());
            return Some(Parsed {
                segments,
                complete: false,
            });
        }
    }
    None
}

/// 全拼解析。输入只允许 a-z 与分隔符 `'`。
pub fn parse_full(input: &str) -> Option<Parsed> {
    let s = input.to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if !s.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'') {
        return None;
    }
    let groups: Vec<&str> = s.split('\'').filter(|g| !g.is_empty()).collect();
    if groups.is_empty() {
        return None;
    }
    let mut segments = Vec::new();
    let last_idx = groups.len() - 1;
    for (i, g) in groups.iter().enumerate() {
        let p = parse_group(g, i == last_idx)?;
        segments.extend(p.segments);
    }
    let complete = segment_complete(groups[last_idx]).is_some();
    Some(Parsed { segments, complete })
}

// ------------------------- 双拼（多方案） -------------------------

struct ShuangpinTables {
    pair: HashMap<String, String>,
    single: HashMap<char, String>,
}

/// 各双拼方案韵母编码（值可能含逗号表示多个可选键，如大牛）。
fn final_mapping(layout: ShuangpinLayout) -> &'static [(&'static str, &'static str)] {
    match layout {
        ShuangpinLayout::Xiaohe => &[
            ("ai", "d"), ("an", "j"), ("ang", "h"), ("ao", "c"), ("ch", "i"),
            ("ei", "w"), ("en", "f"), ("eng", "g"), ("er", "e"), ("ia", "x"),
            ("ian", "m"), ("iang", "l"), ("iao", "n"), ("ie", "p"), ("in", "b"),
            ("ing", "k"), ("iong", "s"), ("iu", "q"), ("ong", "s"), ("ou", "z"),
            ("sh", "u"), ("ua", "x"), ("uai", "k"), ("uan", "r"), ("uang", "l"),
            ("ue", "t"), ("ui", "v"), ("un", "y"), ("uo", "o"), ("v", "v"),
            ("ve", "t"), ("zh", "v"),
        ],
        ShuangpinLayout::Ziranma => &[
            ("ai", "l"), ("an", "j"), ("ang", "h"), ("ao", "k"), ("ch", "i"),
            ("ei", "z"), ("en", "f"), ("eng", "g"), ("er", "e"), ("ia", "w"),
            ("ian", "m"), ("iang", "d"), ("iao", "c"), ("ie", "x"), ("in", "n"),
            ("ing", "y"), ("iong", "s"), ("iu", "q"), ("ong", "s"), ("ou", "b"),
            ("sh", "u"), ("ua", "w"), ("uai", "y"), ("uan", "r"), ("uang", "d"),
            ("ue", "t"), ("ui", "v"), ("un", "p"), ("uo", "o"), ("v", "v"),
            ("ve", "t"), ("zh", "v"),
        ],
        ShuangpinLayout::Microsoft => &[
            ("ai", "l"), ("an", "j"), ("ang", "h"), ("ao", "k"), ("ch", "i"),
            ("ei", "z"), ("en", "f"), ("eng", "g"), ("er", "r"), ("ia", "w"),
            ("ian", "m"), ("iang", "d"), ("iao", "c"), ("ie", "x"), ("in", "n"),
            ("ing", ";"), ("iong", "s"), ("iu", "q"), ("ong", "s"), ("ou", "b"),
            ("sh", "u"), ("ua", "w"), ("uai", "y"), ("uan", "r"), ("uang", "d"),
            ("ue", "t"), ("ui", "v"), ("un", "p"), ("uo", "o"), ("v", "y"),
            ("ve", "v"), ("zh", "v"),
        ],
        ShuangpinLayout::Sogou => &[
            ("ai", "l"), ("an", "j"), ("ang", "h"), ("ao", "k"), ("ch", "i"),
            ("ei", "z"), ("en", "f"), ("eng", "g"), ("er", "r"), ("ia", "w"),
            ("ian", "m"), ("iang", "d"), ("iao", "c"), ("ie", "x"), ("in", "n"),
            ("ing", ";"), ("iong", "s"), ("iu", "q"), ("ong", "s"), ("ou", "b"),
            ("sh", "u"), ("ua", "w"), ("uai", "y"), ("uan", "r"), ("uang", "d"),
            ("ue", "t"), ("ui", "v"), ("un", "p"), ("uo", "o"), ("v", "y"),
            ("ve", "t"), ("zh", "v"),
        ],
        ShuangpinLayout::Jiajia => &[
            ("ai", "s"), ("an", "f"), ("ang", "g"), ("ao", "d"), ("ch", "u"),
            ("ei", "w"), ("en", "r"), ("eng", "t"), ("er", "q"), ("ia", "b"),
            ("ian", "j"), ("iang", "h"), ("iao", "k"), ("ie", "m"), ("in", "l"),
            ("ing", "q"), ("iong", "y"), ("iu", "n"), ("ong", "y"), ("ou", "p"),
            ("sh", "i"), ("ua", "b"), ("uai", "x"), ("uan", "c"), ("uang", "h"),
            ("ue", "x"), ("ui", "v"), ("un", "z"), ("uo", "o"), ("v", "v"),
            ("ve", "x"), ("zh", "v"),
        ],
        ShuangpinLayout::Abc => &[
            ("ai", "l"), ("an", "j"), ("ang", "h"), ("ao", "k"), ("ch", "e"),
            ("ei", "q"), ("en", "f"), ("eng", "g"), ("er", "r"), ("ia", "d"),
            ("ian", "w"), ("iang", "t"), ("iao", "z"), ("ie", "x"), ("in", "c"),
            ("ing", "y"), ("iong", "s"), ("iu", "r"), ("ong", "s"), ("ou", "b"),
            ("sh", "v"), ("ua", "d"), ("uai", "c"), ("uan", "p"), ("uang", "t"),
            ("ue", "m"), ("ui", "m"), ("un", "n"), ("uo", "o"), ("v", "v"),
            ("ve", "m"), ("zh", "a"),
        ],
        ShuangpinLayout::Xiaoyue => &[
            ("ai", "k"), ("an", "j"), ("ang", "h"), ("ao", "s"), ("ch", "i"),
            ("ei", "w"), ("en", "m"), ("eng", "z"), ("ia", "x"), ("ian", "c"),
            ("iang", "v"), ("iao", "n"), ("ie", "p"), ("in", "d"), ("ing", "f"),
            ("iong", "j"), ("iu", "t"), ("ong", "l"), ("ou", "r"), ("sh", "u"),
            ("ua", "f"), ("uai", "c"), ("uan", "g"), ("uang", "v"), ("ue", "b"),
            ("ui", "d"), ("un", "y"), ("uo", "o"), ("v", "q"), ("ve", "b"),
            ("zh", "v"),
        ],
        ShuangpinLayout::Daniu => &[
            ("ai", "h"), ("an", "d"), ("ang", "f"), ("ao", "s"), ("ch", "i"),
            ("ei", "w"), ("en", "k"), ("eng", "j"), ("er", "u"), ("ia", "k"),
            ("ian", "c"), ("iang", "n"), ("iao", "m"), ("ie", "p"), ("in", "b"),
            ("ing", "g"), ("iong", "l"), ("iu", "t"), ("ong", "l"), ("ou", "r"),
            ("sh", "u,v"), ("ua", "q"), ("uai", "g"), ("uan", "z"), ("uang", "x"),
            ("ue", "h"), ("ui", "n,v"), ("un", "y"), ("uo", "o"), ("van", "j"),
            ("ve", "x"), ("vn", "w"), ("zh", "a,o"),
        ],
    }
}

/// 零声母编码模式：1=首字母+末字母/韵母码，2=首字母+韵母码，b'o'/b'e'=固定引导键+韵母码。
fn zero_initial_mode(layout: ShuangpinLayout) -> u8 {
    match layout {
        ShuangpinLayout::Xiaohe | ShuangpinLayout::Ziranma | ShuangpinLayout::Xiaoyue => b'1',
        ShuangpinLayout::Jiajia => b'2',
        ShuangpinLayout::Microsoft | ShuangpinLayout::Sogou | ShuangpinLayout::Abc => b'o',
        ShuangpinLayout::Daniu => b'e',
    }
}

fn split_codes(spec: &str) -> Vec<&str> {
    spec.split(',').filter(|s| !s.is_empty()).collect()
}

/// 韵母/零声母的候选编码列表（未收录返回 None）。
fn final_code_list(layout: ShuangpinLayout, key: &str) -> Option<Vec<&'static str>> {
    let table = final_mapping(layout);
    if let Some((_, spec)) = table.iter().find(|(k, _)| *k == key) {
        return Some(split_codes(spec));
    }
    // 缺省：a/o/e/i/u/v 保持自身；ve/van/vn 回退到 ue/uan/un
    match key {
        "a" | "o" | "e" | "i" | "u" | "v" => {
            // 返回静态字符串需来自表，这里直接在表中未命中时用固定字面量
            Some(vec![match key {
                "a" => "a",
                "o" => "o",
                "e" => "e",
                "i" => "i",
                "u" => "u",
                _ => "v",
            }])
        }
        "ve" => final_code_list(layout, "ue"),
        "van" => final_code_list(layout, "uan"),
        "vn" => final_code_list(layout, "un"),
        _ => None,
    }
}

fn init_code_list(layout: ShuangpinLayout, initial: &str) -> Option<Vec<&'static str>> {
    match initial {
        "zh" | "ch" | "sh" => {
            let table = final_mapping(layout);
            table
                .iter()
                .find(|(k, _)| *k == initial)
                .map(|(_, spec)| split_codes(spec))
        }
        "b" | "p" | "m" | "f" | "d" | "t" | "n" | "l" | "g" | "k" | "h" | "j" | "q"
        | "x" | "r" | "z" | "c" | "s" | "y" | "w" => Some(vec![match initial {
            "b" => "b",
            "p" => "p",
            "m" => "m",
            "f" => "f",
            "d" => "d",
            "t" => "t",
            "n" => "n",
            "l" => "l",
            "g" => "g",
            "k" => "k",
            "h" => "h",
            "j" => "j",
            "q" => "q",
            "x" => "x",
            "r" => "r",
            "z" => "z",
            "c" => "c",
            "s" => "s",
            "y" => "y",
            _ => "w",
        }]),
        _ => None,
    }
}

fn build_shuangpin_tables(layout: ShuangpinLayout) -> ShuangpinTables {
    let mut pair = HashMap::new();
    let mut single = HashMap::new();
    let zero_mode = zero_initial_mode(layout);
    for s in SYLLABLES.split_whitespace() {
        let initial = if s.starts_with("zh") || s.starts_with("ch") || s.starts_with("sh") {
            &s[..2]
        } else if s.as_bytes()[0].is_ascii_alphabetic()
            && !matches!(s.as_bytes()[0], b'a' | b'e' | b'o')
        {
            &s[..1]
        } else {
            ""
        };
        let final_ = &s[initial.len()..];
        if initial.is_empty() {
            // 零声母
            match zero_mode {
                b'1' => {
                    if s.len() == 2 {
                        if s == "a" || s == "e" || s == "o" {
                            single.insert(s.as_bytes()[0] as char, s.to_string());
                        } else {
                            pair.insert(s.to_string(), s.to_string());
                        }
                    } else if let Some(codes) = final_code_list(layout, s) {
                        for fc in codes {
                            let code = format!("{}{}", &s[..1], fc);
                            pair.entry(code).or_insert_with(|| s.to_string());
                        }
                    }
                }
                b'2' => {
                    if s == "a" || s == "e" || s == "o" {
                        single.insert(s.as_bytes()[0] as char, s.to_string());
                    } else if let Some(codes) = final_code_list(layout, s) {
                        for fc in codes {
                            let code = format!("{}{}", &s[..1], fc);
                            pair.entry(code).or_insert_with(|| s.to_string());
                        }
                    }
                }
                guide => {
                    if s.len() == 1 && s.as_bytes()[0] == guide {
                        single.insert(guide as char, s.to_string());
                    } else if let Some(codes) = final_code_list(layout, s) {
                        for fc in codes {
                            let code = format!("{}{}", guide as char, fc);
                            pair.entry(code).or_insert_with(|| s.to_string());
                        }
                    }
                }
            }
            continue;
        }
        let (Some(inits), Some(finals)) = (
            init_code_list(layout, initial),
            final_code_list(layout, final_),
        ) else {
            continue;
        };
        for ic in inits {
            for fc in &finals {
                let code = format!("{ic}{fc}");
                pair.entry(code).or_insert_with(|| s.to_string());
            }
            if let Some(ch) = ic.chars().next() {
                single.entry(ch).or_insert_with(|| initial.to_string());
            }
        }
    }
    ShuangpinTables { pair, single }
}

fn shuangpin_tables(layout: ShuangpinLayout) -> &'static ShuangpinTables {
    use std::sync::Mutex;
    static CACHE: OnceLock<Mutex<HashMap<u8, &'static ShuangpinTables>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = layout as u8;
    if let Ok(map) = cache.lock() {
        if let Some(t) = map.get(&key) {
            return t;
        }
    }
    let t: &'static ShuangpinTables = Box::leak(Box::new(build_shuangpin_tables(layout)));
    if let Ok(mut map) = cache.lock() {
        map.insert(key, t);
    }
    t
}

/// 双拼解析（按指定布局）。输入允许 a-z、`'`，以及微软/搜狗方案用于 ing 的 `;`。
pub fn parse_shuangpin_layout(input: &str, layout: ShuangpinLayout) -> Option<Parsed> {
    let s = input.to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b == b'\'' || b == b';')
    {
        return None;
    }
    let tables = shuangpin_tables(layout);
    let groups: Vec<&str> = s.split('\'').filter(|g| !g.is_empty()).collect();
    if groups.is_empty() {
        return None;
    }
    let mut segments = Vec::new();
    let last_idx = groups.len() - 1;
    let mut complete = true;
    for (gi, g) in groups.iter().enumerate() {
        let bytes = g.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if i + 1 < bytes.len() {
                let code = &g[i..i + 2];
                match tables.pair.get(code) {
                    Some(syll) => {
                        segments.push(syll.clone());
                        i += 2;
                    }
                    None => {
                        if i + 1 == bytes.len() - 1 && gi == last_idx {
                            let ch = bytes[i] as char;
                            if let Some(init) = tables.single.get(&ch) {
                                segments.push(init.clone());
                                complete = false;
                                break;
                            }
                        }
                        return None;
                    }
                }
            } else {
                if gi != last_idx {
                    return None;
                }
                let ch = bytes[i] as char;
                let init = tables.single.get(&ch)?;
                segments.push(init.clone());
                complete = matches!(init.as_str(), "a" | "e" | "o");
                i += 1;
            }
        }
    }
    if segments.is_empty() {
        return None;
    }
    Some(Parsed { segments, complete })
}

/// 小鹤双拼解析（兼容旧接口）。
pub fn parse_shuangpin(input: &str) -> Option<Parsed> {
    parse_shuangpin_layout(input, ShuangpinLayout::Xiaohe)
}

// ------------------------- 模糊音 -------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fuzzy {
    pub z_zh: bool,
    pub c_ch: bool,
    pub s_sh: bool,
    pub n_l: bool,
    pub an_ang: bool,
    pub en_eng: bool,
    pub in_ing: bool,
    pub ian_iang: bool,
    pub uan_uang: bool,
}

impl Default for Fuzzy {
    fn default() -> Self {
        Self::none()
    }
}

impl Fuzzy {
    pub const fn none() -> Self {
        Self {
            z_zh: false,
            c_ch: false,
            s_sh: false,
            n_l: false,
            an_ang: false,
            en_eng: false,
            in_ing: false,
            ian_iang: false,
            uan_uang: false,
        }
    }

    pub const fn common() -> Self {
        Self {
            z_zh: true,
            c_ch: true,
            s_sh: true,
            n_l: true,
            an_ang: true,
            en_eng: true,
            in_ing: true,
            ian_iang: true,
            uan_uang: true,
        }
    }

    pub fn any(&self) -> bool {
        self.z_zh
            || self.c_ch
            || self.s_sh
            || self.n_l
            || self.an_ang
            || self.en_eng
            || self.in_ing
            || self.ian_iang
            || self.uan_uang
    }
}

fn expand_syllable(s: &str, f: &Fuzzy) -> Vec<String> {
    let mut out = vec![s.to_string()];

    let add_init = |from: &str, to: &str, list: &mut Vec<String>| {
        let mut extra = Vec::new();
        for x in list.iter() {
            if let Some(rest) = x.strip_prefix(from) {
                extra.push(format!("{to}{rest}"));
            }
        }
        list.extend(extra);
    };
    if f.z_zh {
        add_init("zh", "z", &mut out);
        add_init("z", "zh", &mut out);
    }
    if f.c_ch {
        add_init("ch", "c", &mut out);
        add_init("c", "ch", &mut out);
    }
    if f.s_sh {
        add_init("sh", "s", &mut out);
        add_init("s", "sh", &mut out);
    }
    if f.n_l {
        add_init("n", "l", &mut out);
        add_init("l", "n", &mut out);
    }

    let add_final = |from: &str, to: &str, list: &mut Vec<String>| {
        let mut extra = Vec::new();
        for x in list.iter() {
            if let Some(rest) = x.strip_suffix(from) {
                // 避免 an 匹配到 ang 的尾部
                if from == "an" && rest.ends_with('g') {
                    continue;
                }
                if from == "en" && rest.ends_with('g') {
                    continue;
                }
                if from == "in" && rest.ends_with('g') {
                    continue;
                }
                extra.push(format!("{rest}{to}"));
            }
        }
        list.extend(extra);
    };
    if f.an_ang {
        add_final("ang", "an", &mut out);
        add_final("an", "ang", &mut out);
    }
    if f.en_eng {
        add_final("eng", "en", &mut out);
        add_final("en", "eng", &mut out);
    }
    if f.in_ing {
        add_final("ing", "in", &mut out);
        add_final("in", "ing", &mut out);
    }
    if f.ian_iang {
        add_final("iang", "ian", &mut out);
        add_final("ian", "iang", &mut out);
    }
    if f.uan_uang {
        add_final("uang", "uan", &mut out);
        add_final("uan", "uang", &mut out);
    }
    out
}

/// 为一组音节生成模糊音变体 key（最多 `cap` 个）。
pub fn expand_fuzzy_keys(segments: &[String], f: &Fuzzy, cap: usize) -> Vec<String> {
    if !f.any() {
        return vec![segments.join("'")];
    }
    let mut keys = vec![String::new()];
    for seg in segments {
        let alts = expand_syllable(seg, f);
        let mut next = Vec::new();
        for k in &keys {
            for a in &alts {
                if next.len() >= cap {
                    break;
                }
                if k.is_empty() {
                    next.push(a.clone());
                } else {
                    next.push(format!("{k}'{a}"));
                }
            }
        }
        keys = next;
    }
    keys
}

/// 从原始字母串计算简拼 jp：每个字母对应一个首字母（zh/ch/sh 也只取 z/c/s）。
pub fn jianpin_of_letters(input: &str) -> Option<String> {
    if input.is_empty() || !input.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let b = input.as_bytes();
    let mut parts: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if i + 1 < b.len() && matches!(&input[i..i + 2], "zh" | "ch" | "sh") {
            parts.push(&input[i..i + 1]);
            i += 2;
        } else {
            parts.push(&input[i..i + 1]);
            i += 1;
        }
    }
    if parts.len() < 2 {
        return None;
    }
    Some(parts.join("'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_basic() {
        let p = parse_full("zhongguo").unwrap();
        assert_eq!(p.segments, vec!["zhong", "guo"]);
        assert!(p.complete);
        assert_eq!(p.key_prefix(), "zhong'guo");
        assert_eq!(p.jp(), "z'g");

        let p = parse_full("zho").unwrap();
        assert_eq!(p.segments, vec!["zho"]);
        assert!(!p.complete);
        assert_eq!(p.key_prefix(), "zho");

        let p = parse_full("zhongg").unwrap();
        assert_eq!(p.segments, vec!["zhong", "g"]);
        assert!(!p.complete);
        assert_eq!(p.key_prefix(), "zhong'g");

        let p = parse_full("xian").unwrap();
        assert_eq!(p.segments, vec!["xian"]);
        assert!(p.complete);

        let p = parse_full("xi'an").unwrap();
        assert_eq!(p.segments, vec!["xi", "an"]);
        assert!(p.complete);

        assert!(parse_full("zg").is_none());
        let p = parse_full("lv").unwrap();
        assert_eq!(p.segments, vec!["lv"]);
    }

    #[test]
    fn xiaohe_basic() {
        // 小鹤：zhong = vs，guo = go
        let p = parse_shuangpin("vsgo").unwrap();
        assert_eq!(p.segments, vec!["zhong", "guo"]);
        assert!(p.complete);
        assert_eq!(p.key_prefix(), "zhong'guo");

        // 单声母 v -> zh（不完整）
        let p = parse_shuangpin("v").unwrap();
        assert_eq!(p.segments, vec!["zh"]);
        assert!(!p.complete);

        // 零声母
        let p = parse_shuangpin("ah").unwrap();
        assert_eq!(p.segments, vec!["ang"]);
        assert!(p.complete);

        let p = parse_shuangpin("ai").unwrap();
        assert_eq!(p.segments, vec!["ai"]);
        assert!(p.complete);

        // ju = ju, jue = jt
        let p = parse_shuangpin("ju").unwrap();
        assert_eq!(p.segments, vec!["ju"]);
        let p = parse_shuangpin("jt").unwrap();
        assert_eq!(p.segments, vec!["jue"]);
    }

    #[test]
    fn shuangpin_variants() {
        let key = |input: &str, layout: ShuangpinLayout| {
            parse_shuangpin_layout(input, layout).map(|p| p.key_prefix())
        };
        // 自然码：zhong=vs，ai=ai（零声母 2 字母保持原样）
        assert_eq!(key("vs", ShuangpinLayout::Ziranma).as_deref(), Some("zhong"));
        assert_eq!(key("ai", ShuangpinLayout::Ziranma).as_deref(), Some("ai"));
        // 微软：ing=;，零声母 o 引导（ai=ol）
        assert_eq!(key("x;", ShuangpinLayout::Microsoft).as_deref(), Some("xing"));
        assert_eq!(key("ol", ShuangpinLayout::Microsoft).as_deref(), Some("ai"));
        assert_eq!(key("vs", ShuangpinLayout::Microsoft).as_deref(), Some("zhong"));
        // 搜狗：ing=;，ve=t
        assert_eq!(key("x;", ShuangpinLayout::Sogou).as_deref(), Some("xing"));
        assert_eq!(key("jt", ShuangpinLayout::Sogou).as_deref(), Some("jue"));
        // 加加：zhong=vy，ai=as（零声母首字母+韵母码）
        assert_eq!(key("vy", ShuangpinLayout::Jiajia).as_deref(), Some("zhong"));
        assert_eq!(key("as", ShuangpinLayout::Jiajia).as_deref(), Some("ai"));
        // ABC：zhong=as（zh=a, ong=s），ai=ol
        assert_eq!(key("as", ShuangpinLayout::Abc).as_deref(), Some("zhong"));
        assert_eq!(key("ol", ShuangpinLayout::Abc).as_deref(), Some("ai"));
        // 小月：zhong=vl，ang=ah，ai=ai
        assert_eq!(key("vl", ShuangpinLayout::Xiaoyue).as_deref(), Some("zhong"));
        assert_eq!(key("ah", ShuangpinLayout::Xiaoyue).as_deref(), Some("ang"));
        assert_eq!(key("ai", ShuangpinLayout::Xiaoyue).as_deref(), Some("ai"));
        // 大牛：zh 支持 a/o 两个键（al/ol 都是 zhong），零声母 e 引导（ai=eh）
        assert_eq!(key("al", ShuangpinLayout::Daniu).as_deref(), Some("zhong"));
        assert_eq!(key("ol", ShuangpinLayout::Daniu).as_deref(), Some("zhong"));
        assert_eq!(key("eh", ShuangpinLayout::Daniu).as_deref(), Some("ai"));
        let p = parse_shuangpin_layout("u", ShuangpinLayout::Daniu).unwrap();
        assert_eq!(p.segments, vec!["sh"]);
        assert!(!p.complete);
        // 单声母不完整
        let p = parse_shuangpin_layout("v", ShuangpinLayout::Xiaohe).unwrap();
        assert_eq!(p.segments, vec!["zh"]);
        assert!(!p.complete);
    }

    #[test]
    fn fuzzy_expand() {
        let segs = vec!["zhong".to_string(), "guo".to_string()];
        let f = Fuzzy::common();
        let keys = expand_fuzzy_keys(&segs, &f, 64);
        assert!(keys.contains(&"zhong'guo".to_string()));
        assert!(keys.contains(&"zong'guo".to_string()));
        assert!(keys.contains(&"zhong'go".to_string()) == false);
    }

    #[test]
    fn jianpin() {
        assert_eq!(jianpin_of_letters("zg").unwrap(), "z'g");
        assert_eq!(jianpin_of_letters("zhg").unwrap(), "z'g");
        assert_eq!(jianpin_of_letters("zgrm").unwrap(), "z'g'r'm");
        assert!(jianpin_of_letters("z").is_none());
    }
}
