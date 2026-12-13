# jcd-export

[VegaCAD 官网](https://vgcad.com/) · [JCD 文件格式与兼容性研究](https://vgcad.com/technical/)

用 Rust 读取 JCD 文件，生成 JPG 预览，查看对象层级，或将原始点和已有网格导出为 CSV、OBJ 和 STL。预览由 CPU 绘制，无需安装 CAD 软件或外部材质库。

![用示例代码生成的戒指正视图、右视图、顶视图和等轴测图](examples/ring.jpg)

上图由 [Rust 示例](examples/ring.rs) 在内存中构造的戒圈、镶座和宝石网格生成。颜色按图层分配。自己的 JCD 如果主要由曲面组成，预览会显示曲面控制网。

## 快速开始

使用 Rust 1.85 或更高版本。默认启用 `jpeg` 功能，首次构建需要获取 [jpeg-encoder](https://crates.io/crates/jpeg-encoder) 依赖。没有 JCD 文件也可以先运行示例。

```sh
cargo fetch --locked
cargo test --offline --locked
cargo run --offline --locked --example ring -- ring.jpg
```

把 `model.jcd` 换成自己的文件。所有文件输出命令都要求目标路径尚不存在。

```sh
cargo run --offline --locked -- probe model.jcd
cargo run --offline --locked -- inspect model.jcd
cargo run --offline --locked -- jpg model.jcd preview.jpg
cargo run --offline --locked -- jpg model.jcd sheet.jpg --views 4 --size 1600x1200 --quality 95
cargo run --offline --locked -- jpg model.jcd edges.jpg --views 2 --wireframe
cargo run --offline --locked -- points model.jcd points.csv
cargo run --offline --locked -- obj model.jcd meshes.obj
cargo run --offline --locked -- stl model.jcd triangles.stl
```

| 命令 | 结果 |
| --- | --- |
| `probe` | 最多读取前 25 字节，显示容器种类和文件大小。只验证前缀。 |
| `inspect` | 解析对象流，将对象编号、父编号、类型、图层、点数和多边形数以 CSV 写到标准输出。 |
| `jpg` 或 `jpeg` | 生成正交预览。曲线绘制控制折线，曲面绘制控制网，块按段绘制轮廓，已有网格使用基础光照和深度缓冲。 |
| `points` | 写出 Type 2、3 的控制点，Type 4 的顶点和 Type 5 的轮廓点。Type 5 的标志列留空。 |
| `obj` | 每个含面的 Type 4 对象对应一个 `mesh_<id>`，保留多边形。 |
| `stl` | 写出二进制 STL。任一面含三个以上顶点或三角形面积为零时，整次导出失败。 |

## JPG 预览选项

| 参数 | 默认值 | 用法 |
| --- | --- | --- |
| `--views` | `1` | `1` 为等轴测图。双视图 `2` 从左到右为正视、等轴测。四视图 `4` 上排为正视、右视，下排为顶视、等轴测。 |
| `--size` | `1024x1024` | 整张图的宽和高，每边 128 至 4096 像素。各视图分别居中、等比缩放，比例可能不同。 |
| `--quality` | `95` | JPEG 质量从 1 到 100，使用 4:4:4 色度采样。 |
| `--wireframe` | 关闭 | 只显示网格的原始边线，便于检查多边形边界。 |

曲线、曲面控制网和块轮廓分别使用金色、浅蓝色和绿色。网格以图层编号循环着色，不读取模型的实际材质。默认填充非退化三角面和顶点不超过 32 个的严格凸平面多边形。其他面回退到边线显示。纯索引引用或空文档没有可绘制几何时会报错。

命令会报告每个模型的线段数、三角形数、回退到轮廓的面数，以及未展开的外部引用数。后者可能影响宝石等零件的完整性。单张预览最多处理 200 万个线段和三角形，并限制累计绘制工作量。遇到像素工作量超限可减少视图或缩小输出尺寸。

## 对照清单与几何

**先看对象清单。** 文件只有曲线和曲面时，可以导出控制点 CSV。只有 Type 4 记录包含可直接提取的网格。文件里有多边形时优先选 OBJ。

对象按文件顺序深度优先编号，从 1 开始，父编号 0 代表顶层。点表中的索引在每个对象内从 0 开始。OBJ 面使用从 1 开始的全文件顶点编号。多个命令使用相同的对象编号，便于对照。

例如，一个组内有一个三角网格时，`inspect` 可能输出以下内容。`mesh_2` 对应第三行，父对象为第 1 号组。

```csv
id,parent,type,layer,points,polygons
1,0,32,0,0,0
2,1,4,0,3,1
```

## 适用范围

- 识别签名 `SILKIDEASIGN0100`。支持曲线 (2)、曲面 (3)、网格 (4)、块 (5)、组 (32)、辅助轴 (90) 和索引引用 (99)。遇到未知类型、截断、非法计数或尾随字节时报告错误。根对象计为第 1 层，最大深度 32。
- 按文件存储坐标导出，不叠加对象或组矩阵，不换算单位。保留翻面标志的效果。网格导出检查面大小、索引和有限坐标，不检查水密性、自交或可制造性。没有可用网格时，OBJ 和 STL 会报错。
- **导出可能包含隐藏对象和布尔运算的中间几何。** 工具不计算曲面、布尔结果或可见性，不展开外部引用，不读取材质库，也不写回 JCD。导出结果可能只覆盖模型的一部分。分享输出前请检查内容。
- 除 `probe` 外，命令行输入上限为 64 MiB。文件输出只创建新文件，已有路径会报错。命令返回非零退出码表示失败。

## 在 Rust 中使用

```rust
use jcd_export::{export, model::parse_document};

fn inventory(bytes: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let doc = parse_document(bytes)?;
    let mut csv = Vec::new();
    export::write_inventory(&doc, &mut csv)?;
    Ok(csv)
}
```

`parse_document` 接收调用方提供的字节切片，调用方自行控制输入大小。原始材质键保存在 `ObjectBase::name`，不会写入导出文件。导出函数接收 `std::io::Write`，出错时调用方应丢弃已经写出的部分数据。

用 `write_jpg` 可以直接生成 JPEG 字节。需要自定义后处理时，可以先调用 `render_rgb` 取得从上到下排列的 RGB8 像素，再交给 `encode_jpg`。

```rust
use jcd_export::{export::{PreviewOptions, write_jpg}, model::parse_document};

fn preview(bytes: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let doc = parse_document(bytes)?;
    let options = PreviewOptions { views: 4, ..Default::default() };
    let mut jpg = Vec::new();
    let report = write_jpg(&doc, &mut jpg, &options)?;
    eprintln!("未展开的索引引用数 {}", report.unresolved_references);
    Ok(jpg)
}
```

## 构建选项与许可

只需要解析、CSV、OBJ、STL 或 RGB 像素时，可以关闭默认功能。以下配置不编译第三方依赖。

```sh
cargo build --locked --no-default-features
cargo test --locked --no-default-features
```

本项目使用 [Apache-2.0](LICENSE) 许可。可选的 JPEG 编码器 [jpeg-encoder 0.6.1](https://crates.io/crates/jpeg-encoder/0.6.1) 标注许可为 `(MIT OR Apache-2.0) AND IJG`。

This software is based in part on the work of the Independent JPEG Group.
