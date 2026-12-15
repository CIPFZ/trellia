# ADR-032 对话示例直接依赖 unicode-segmentation，egui 后端预检追加字体

2026-12-15 · 总控裁决 ADR-031 两项待裁决后实施 · 扩展 UC-25，不修订 SPEC 原文

## 背景

[ADR-031](ADR-031-dialogue-reader.md) 为避免白名单外依赖，在示例内自行实现受限的扩展字素切分，并把是否直接依赖 unicode-segmentation、是否让后端对 `RunConfig.font_path` 做隔离解析列为待裁决。

项目负责人已按 AGENT.md 3.3 授权以下两项：

1. `hello_window` 可直接依赖 unicode-segmentation 1.13.3。它已随 epaint 进入 Cargo.lock，不增加下载与编译单元。只为该示例在 `scripts/check_deps.sh` 中登记例外，不扩大其他 crate 的白名单，SPEC §1.5 原文不变。
2. `trellia-egui` 在打开窗口前预检 `font_path`，不增加第三方字体解析依赖。

替换前用同一语料比对了自实现切分与 unicode-segmentation。目标范围内的结果逐项一致，包括汉字、组合重音、假名浊点、谚文、肤色修饰、变体选择符、ZWJ 序列、区域与标签旗帜、键帽、CRLF 和控制符。自实现在天城文连字、泰文、泰米尔文元音和 Prepend 上多切。约 1 MB 文本的切分耗时从 7.4 ms 变为 12.7 ms，对单句排版可忽略。

## 决策

### 字素切分

1. `hello_window` 直接依赖 `unicode-segmentation = "1.13.3"`，复用 Cargo.lock 已有版本。`segment::grapheme_ends` 只封装其扩展字素簇。删除自实现的切分属性表与 GB 规则。
2. 中文禁则、断行类别、分页、锚点重定位和字形安全边界保持示例内实现，不引入 cosmic-text 或其他文本布局依赖。
3. `check_deps.sh` 新增逐示例的例外表 `EXAMPLE_EXTRA`，目前只有 `hello_window -> unicode-segmentation`。其他示例添加同一依赖仍会被拒绝。

### 字体预检

4. `trellia_egui::inspect_font(&Arc<FontData>, inspect)` 在名为 `font-probe` 的作用域线程中，用 epaint 构建只含该字面的字体集。字符映射非空时把字体视图交给 `inspect`，解析与检查在同一次解析中完成。字体数据以 `Arc` 共享，不复制字节，线程结束后不再持有。
5. `run` 在创建原生窗口前读取一次 `font_path` 并调用预检，通过后把同一份 `Arc<FontData>` 装入字体定义。不可读返回 `FontIssue::Read`，无法解析返回 `FontIssue::Parse`。两者都带路径（及字面索引），可从 `anyhow::Error` 下转。未配置 `font_path` 时不读文件、不解析、不起线程。默认字体及回退顺序不变，公开的 `font_definitions(bytes)` 保持原签名和行为。
6. 后端只判断能否解析，不检查任何文案的字符覆盖。对话示例在 `inspect` 回调里核对对白所需字符，后端与示例共用同一套隔离解析。
7. 隔离只拦截该线程中的 panic，依赖 `panic = "unwind"`。不防护进程中止、栈溢出、死循环和内存耗尽，不承诺能处理任意异常或恶意字体文件。skrifa 延迟读取字体表，截断或损坏的文件未必在解析时 panic，因此字符映射为空也视为解析失败。epaint 的 `has_glyph` 在单字面族中恒为 false，覆盖检查改读字符映射。

## 后果

- 扩展字素的正确性随 unicode-segmentation 升级。Cargo.lock 中的版本由 epaint 与本示例共同约束，升级 egui 时一并核对。
- 新增公开项 `FontIssue`、`inspect_font`。旧调用方的 `run` 签名不变，原本在 eframe 创建阶段 panic 的损坏字体，现在改为在打开窗口前返回错误。
- 预检多一次解析（单字面、1×1 像素密度，无图集上传），只在配置了额外字体时发生。

## 替代方案

1. 继续维护自实现切分：覆盖不完整，Unicode 版本更新要手工跟进。
2. 后端直接调用 skrifa 或 ttf-parser 预检：增加直接依赖，并与 epaint 的实际解析结果可能不一致。
3. 在主线程用 `catch_unwind` 包住解析：panic 消息仍经全局钩子输出，`FontsImpl` 也不保证展开安全；独立线程边界更清晰。
