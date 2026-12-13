# jcd-export

[VegaCAD 官网](https://vgcad.com/) · [JCD 文件格式与兼容性研究](https://vgcad.com/technical/)

用 Rust 读取 JCD 对象流，查看对象层级，导出原始点或文件中已有的多边形网格。库和命令行工具只依赖 Rust 标准库，不需要安装 CAD 软件。

**先看对象清单。** 文件只有曲线和曲面时，可以导出控制点 CSV。只有 Type 4 记录包含可直接提取的网格。文件里有多边形时优先选 OBJ。

## 快速开始

使用 Rust 2024 版工具链（Rust 1.85 或更高版本）。在本目录运行以下命令，把 `model.jcd` 换成自己的文件。测试会在内存中构造样本，不需要下载模型。

```sh
cargo test --offline --locked
cargo run --offline --locked -- probe model.jcd
cargo run --offline --locked -- inspect model.jcd
cargo run --offline --locked -- points model.jcd points.csv
cargo run --offline --locked -- obj model.jcd meshes.obj
cargo run --offline --locked -- stl model.jcd triangles.stl
```

| 命令 | 结果 |
| --- | --- |
| `probe` | 最多读取前 25 字节，显示容器种类和文件大小。只验证前缀。 |
| `inspect` | 解析对象流，将对象编号、父编号、类型、图层、点数和多边形数以 CSV 写到标准输出。 |
| `points` | 写出 Type 2、3 的控制点，Type 4 的顶点和 Type 5 的轮廓点。Type 5 的标志列留空。 |
| `obj` | 每个含面的 Type 4 对象对应一个 `mesh_<id>`，保留多边形。 |
| `stl` | 写出二进制 STL。任一面含三个以上顶点或三角形面积为零时，整次导出失败。 |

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

`parse_document` 接收调用方提供的字节切片，调用方自行控制输入大小。原始材质键保存在 `ObjectBase::name`，不会写入 CSV、OBJ 或 STL。导出函数接收 `std::io::Write`，出错时调用方应丢弃已经写出的部分数据。
