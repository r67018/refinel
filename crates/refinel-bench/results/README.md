# Refinel 中間表現ベンチマーク結果

96 試行の集計レポート、自己完結した実行マニフェスト、構造化 JSON、比較チャートを収録しています。

## 収録ファイル

- `runs/run_*.json`: 96 試行分の自己完結マニフェスト。全試行の `stats` をインライン化し、外部ログパスは空文字に正規化済み
- `summary.json`: `refinel-bench summarize` による集計結果
- `analysis_details.json`: 方式別比率、モデル別詳細統計、初回失敗 15 件の内訳
- `chart.html`: 728px 幅の比較チャート。ブラウザ単体表示時はダークテーマのフォールバック色を適用

## 評価目的と実験設計

Refinel のアプリ定義フォーマットとして 4 方式を比較し、LLM 生成の成功率・速度・トークン消費・コード規模を定量評価しました。

- 対象方式: `JSONのみ`・`UIはJSON・ロジックはDSL`・`すべてDSL`・`すべてTS風DSL` の 4 方式
- 対象モデル構成: `Gemini Helium Low`・`Gemini Helium High`・`DeepSeek V4.1 Flash 1214 Low`・`DeepSeek V4.1 Flash 1214 High` の 4 構成
- 対象課題: 業務アプリ 6 課題。4 方式 × 4 モデル構成 × 6 課題 = 計 96 試行
- 修復ルール: 検証失敗時はエラー内容を与えて最大 3 試行まで自動修復
- 検証ゲート: デコード、静的検証、SwiftUI・Web・Compose・WinUI3・GTK4 の 5 ターゲット AOT コンパイル、全 57 項目のランタイムアサーション
- 課題別ランタイム検証項目数: `invoice_billing` 8 件、`inventory_validation` 8 件、`approval_workflow` 10 件、`sla_analytics` 8 件、`crm_feature_extension` 9 件、`subscription_proration` 14 件
- ツール使用監査: 許可外ツール呼び出しは全 96 試行で 0 回
- トークン記録: Gemini Helium 系 48 試行はトランスクリプトから集計済み。DeepSeek 系 48 試行は呼び出し経路の制約でトークン数が取得不可のため `-` と記載

## ゴールデン解答の基準コード規模

`refinel-bench baseline` で計測した 6 課題の基準コード規模です。倍率は `すべてDSL` を 1.00 倍とした値です。

| 課題 | すべてDSL 行数 | すべてDSL 文字数 | TS風DSL 行数 | TS風DSL 文字数 | TS風DSL 行倍率 | TS風DSL 文字倍率 | ハイブリッド 行数 | ハイブリッド 文字数 | ハイブリッド 行倍率 | ハイブリッド 文字倍率 | JSONのみ 行数 | JSONのみ 文字数 | JSONのみ 行倍率 | JSONのみ 文字倍率 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| invoice_billing | 63 | 3895 | 110 | 4185 | 1.75倍 | 1.07倍 | 387 | 10256 | 6.14倍 | 2.63倍 | 1099 | 29159 | 17.44倍 | 7.49倍 |
| inventory_validation | 79 | 4459 | 135 | 4784 | 1.71倍 | 1.07倍 | 400 | 10767 | 5.06倍 | 2.41倍 | 1187 | 31099 | 15.03倍 | 6.97倍 |
| approval_workflow | 77 | 4687 | 124 | 4924 | 1.61倍 | 1.05倍 | 451 | 12323 | 5.86倍 | 2.63倍 | 1261 | 35524 | 16.38倍 | 7.58倍 |
| sla_analytics | 70 | 4349 | 122 | 4641 | 1.74倍 | 1.07倍 | 401 | 10679 | 5.73倍 | 2.46倍 | 1194 | 31587 | 17.06倍 | 7.26倍 |
| crm_feature_extension | 97 | 7053 | 155 | 7485 | 1.60倍 | 1.06倍 | 624 | 17319 | 6.43倍 | 2.46倍 | 1903 | 51042 | 19.62倍 | 7.24倍 |
| subscription_proration | 120 | 8681 | 181 | 9098 | 1.51倍 | 1.05倍 | 821 | 23327 | 6.84倍 | 2.69倍 | 2008 | 56135 | 16.73倍 | 6.47倍 |
| TOTAL | 506 | 33124 | 827 | 35117 | 1.63倍 | 1.06倍 | 3084 | 84671 | 6.09倍 | 2.56倍 | 8652 | 234546 | 17.10倍 | 7.08倍 |

## 全モデル横断 方式別サマリー

各方式 24 試行の集計です。数値欄は `平均 / 中央値` を示します。

| 方式 | 初回静的通過 | 初回完全合格 | 最終合格 | 試行回数 | 初回秒数 | 総秒数 | 整形行数 | 整形文字数 | 生行数 | 生文字数 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| JSONのみ | 22/24 | 22/24 | 24/24 | 1.08 / 1.00 | 42.6s / 34.0s | 44.1s / 34.0s | 1661 / 1614 | 47191 / 49487 | 1143 / 1102 | 37592 / 38365 |
| UIはJSON・ロジックはDSL | 23/24 | 23/24 | 24/24 | 1.04 / 1.00 | 32.3s / 28.3s | 32.6s / 28.3s | 658 / 625 | 19021 / 17377 | 459 / 460 | 16439 / 16021 |
| すべてDSL | 18/24 | 18/24 | 24/24 | 1.29 / 1.00 | 27.3s / 16.5s | 31.6s / 26.4s | 96 / 90 | 6955 / 6184 | 166 / 139 | 7799 / 6944 |
| すべてTS風DSL | 18/24 | 18/24 | 24/24 | 1.25 / 1.00 | 22.1s / 19.8s | 24.4s / 19.8s | 151 / 140 | 6885 / 6052 | 183 / 163 | 7227 / 6512 |

`すべてDSL` を基準とした整形後コード規模の比率です。

| 方式 | 行数 平均倍率 | 行数 中央値倍率 | 文字数 平均倍率 | 文字数 中央値倍率 |
| --- | --- | --- | --- | --- |
| JSONのみ | 17.26倍 | 17.83倍 | 6.79倍 | 8.00倍 |
| UIはJSON・ロジックはDSL | 6.84倍 | 6.91倍 | 2.73倍 | 2.81倍 |
| すべてDSL | 1.00倍 | 1.00倍 | 1.00倍 | 1.00倍 |
| すべてTS風DSL | 1.57倍 | 1.55倍 | 0.99倍 | 0.98倍 |

## モデル別 詳細数値集計

数値欄は `平均 / 中央値` を示します。DeepSeek 系のトークン数は取得不可のため `-` です。

### Gemini Helium Low

| 方式 | 初回静的通過 | 初回完全合格 | 最終合格 | 試行回数 | 初回秒数 | 総秒数 | 整形行数 | 整形文字数 | 生行数 | 生文字数 | 初回出力トークン | 総出力トークン | 入力トークン |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| JSONのみ | 6/6 | 6/6 | 6/6 | 1.00 / 1.00 | 25.0s / 21.5s | 25.0s / 21.5s | 1498 / 1314 | 41138 / 36320 | 988 / 784 | 31834 / 26571 | 8910 / 7598 | 8922 / 7610 | 29418 / 25448 |
| UIはJSON・ロジックはDSL | 6/6 | 6/6 | 6/6 | 1.00 / 1.00 | 15.0s / 13.0s | 15.0s / 13.0s | 564 / 515 | 15631 / 14298 | 388 / 325 | 13428 / 11895 | 5063 / 4386 | 5075 / 4399 | 23989 / 22102 |
| すべてDSL | 6/6 | 6/6 | 6/6 | 1.00 / 1.00 | 10.0s / 9.5s | 10.0s / 9.5s | 94 / 84 | 6533 / 5390 | 158 / 137 | 7287 / 6052 | 3178 / 2778 | 3188 / 2787 | 20456 / 19512 |
| すべてTS風DSL | 5/6 | 5/6 | 6/6 | 1.17 / 1.00 | 10.0s / 9.5s | 11.2s / 10.0s | 143 / 135 | 6323 / 5746 | 174 / 163 | 6637 / 6282 | 2976 / 2777 | 3322 / 2995 | 30217 / 25799 |

### Gemini Helium High

| 方式 | 初回静的通過 | 初回完全合格 | 最終合格 | 試行回数 | 初回秒数 | 総秒数 | 整形行数 | 整形文字数 | 生行数 | 生文字数 | 初回出力トークン | 総出力トークン | 入力トークン |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| JSONのみ | 6/6 | 6/6 | 6/6 | 1.00 / 1.00 | 53.2s / 51.0s | 53.2s / 51.0s | 1862 / 1680 | 54198 / 50902 | 1386 / 1240 | 45067 / 43294 | 18339 / 17238 | 18355 / 17254 | 38849 / 35094 |
| UIはJSON・ロジックはDSL | 6/6 | 6/6 | 6/6 | 1.00 / 1.00 | 38.2s / 36.0s | 38.2s / 36.0s | 728 / 638 | 21629 / 18725 | 528 / 516 | 18891 / 16776 | 12597 / 11762 | 12610 / 11775 | 31529 / 30058 |
| すべてDSL | 6/6 | 6/6 | 6/6 | 1.00 / 1.00 | 40.2s / 38.5s | 40.2s / 38.5s | 108 / 96 | 8374 / 7096 | 202 / 151 | 9691 / 7630 | 13140 / 12816 | 13244 / 13094 | 30418 / 29863 |
| すべてTS風DSL | 5/6 | 5/6 | 6/6 | 1.17 / 1.00 | 32.2s / 29.5s | 34.2s / 32.0s | 165 / 145 | 8006 / 6782 | 215 / 178 | 8567 / 7568 | 10275 / 9472 | 10931 / 10165 | 40090 / 31810 |

### DeepSeek V4.1 Flash 1214 Low

| 方式 | 初回静的通過 | 初回完全合格 | 最終合格 | 試行回数 | 初回秒数 | 総秒数 | 整形行数 | 整形文字数 | 生行数 | 生文字数 | 初回出力トークン | 総出力トークン | 入力トークン |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| JSONのみ | 5/6 | 5/6 | 6/6 | 1.17 / 1.00 | 34.1s / 32.5s | 37.0s / 32.5s | 1591 / 1461 | 44968 / 44764 | 1081 / 1066 | 35485 / 36204 | - | - | - |
| UIはJSON・ロジックはDSL | 5/6 | 5/6 | 6/6 | 1.17 / 1.00 | 25.1s / 16.5s | 26.4s / 19.4s | 659 / 600 | 19068 / 16886 | 410 / 408 | 15780 / 14014 | - | - | - |
| すべてDSL | 3/6 | 3/6 | 6/6 | 1.67 / 1.50 | 14.2s / 15.0s | 22.4s / 20.5s | 87 / 84 | 6076 / 5286 | 142 / 122 | 6593 / 5760 | - | - | - |
| すべてTS風DSL | 2/6 | 2/6 | 6/6 | 1.67 / 2.00 | 20.5s / 16.8s | 26.3s / 26.1s | 148 / 140 | 6760 / 6084 | 173 / 162 | 6996 / 6568 | - | - | - |

### DeepSeek V4.1 Flash 1214 High

| 方式 | 初回静的通過 | 初回完全合格 | 最終合格 | 試行回数 | 初回秒数 | 総秒数 | 整形行数 | 整形文字数 | 生行数 | 生文字数 | 初回出力トークン | 総出力トークン | 入力トークン |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| JSONのみ | 5/6 | 5/6 | 6/6 | 1.17 / 1.00 | 58.1s / 50.0s | 61.3s / 50.0s | 1691 / 1647 | 48462 / 47664 | 1117 / 1120 | 37984 / 37038 | - | - | - |
| UIはJSON・ロジックはDSL | 6/6 | 6/6 | 6/6 | 1.00 / 1.00 | 50.8s / 55.8s | 50.8s / 55.8s | 682 / 640 | 19755 / 18593 | 507 / 486 | 17656 / 17452 | - | - | - |
| すべてDSL | 3/6 | 3/6 | 6/6 | 1.50 / 1.50 | 45.0s / 53.5s | 53.9s / 57.0s | 95 / 94 | 6836 / 6372 | 164 / 148 | 7623 / 6944 | - | - | - |
| すべてTS風DSL | 6/6 | 6/6 | 6/6 | 1.00 / 1.00 | 25.9s / 25.9s | 25.9s / 25.9s | 146 / 135 | 6451 / 5690 | 172 / 164 | 6707 / 6130 | - | - | - |

## 初回失敗 15 件の根本原因一覧

全 96 試行のうち 15 件が初回失敗しましたが、自動修復後に全件が最終合格しました。AOT コンパイルとランタイム実行での初回失敗は 0 件です。

| モデル | 方式 | 課題 | 試行数 | 初回失敗段階 | 根本原因 |
| --- | --- | --- | --- | --- | --- |
| DeepSeek V4.1 Flash 1214 Low | JSONのみ | approval_workflow | 2 | 静的検証 | `:size` プロパティに数値や `:space/*` トークン以外の値を指定 |
| DeepSeek V4.1 Flash 1214 High | JSONのみ | approval_workflow | 2 | 静的検証 | `:size` プロパティに数値や `:space/*` トークン以外の値を指定 |
| DeepSeek V4.1 Flash 1214 Low | UIはJSON・ロジックはDSL | inventory_validation | 2 | 静的検証 | `:value` プロパティへ `:string` ではなく `:int` 型を渡した型不一致 |
| DeepSeek V4.1 Flash 1214 Low | すべてDSL | approval_workflow | 2 | ペイロード構文 | S 式の閉じ括弧不足による構文エラー |
| DeepSeek V4.1 Flash 1214 Low | すべてDSL | sla_analytics | 2 | ペイロード構文 | S 式の閉じ括弧不足による構文エラー |
| DeepSeek V4.1 Flash 1214 Low | すべてDSL | subscription_proration | 3 | ペイロード構文 | S 式の閉じ括弧不足による構文エラー、2 回目も修復を要し 3 回目で合格 |
| DeepSeek V4.1 Flash 1214 High | すべてDSL | invoice_billing | 2 | ペイロード構文 | S 式の閉じ括弧不足による構文エラー |
| DeepSeek V4.1 Flash 1214 High | すべてDSL | sla_analytics | 2 | スキーマ・DSL構文 | 純粋関数宣言の引数・戻り値形式が DSL 仕様に不適合 |
| DeepSeek V4.1 Flash 1214 High | すべてDSL | subscription_proration | 2 | ペイロード構文 | S 式の閉じ括弧不足による構文エラー |
| Gemini Helium Low | すべてTS風DSL | sla_analytics | 2 | 静的検証 | `:color` プロパティへ式を直接記述し、状態分岐 `when` を使わなかった違反 |
| Gemini Helium High | すべてTS風DSL | sla_analytics | 2 | 静的検証 | `:color` プロパティへ式を直接記述し、状態分岐 `when` を使わなかった違反 |
| DeepSeek V4.1 Flash 1214 Low | すべてTS風DSL | inventory_validation | 2 | スキーマ・DSL構文 | 関数呼び出し名として `not` を不正に使用 |
| DeepSeek V4.1 Flash 1214 Low | すべてTS風DSL | invoice_billing | 2 | スキーマ・DSL構文 | 空の式ブロックによる TS-DSL 構文エラー |
| DeepSeek V4.1 Flash 1214 Low | すべてTS風DSL | sla_analytics | 2 | 静的検証 | `:color` プロパティへ式を直接記述し、状態分岐 `when` を使わなかった違反 |
| DeepSeek V4.1 Flash 1214 Low | すべてTS風DSL | subscription_proration | 2 | スキーマ・DSL構文 | Node ID へ文字列ではなくテンプレート文字列を記述した TS-DSL 構文エラー |

## タスク別全 96 試行の明細

### Gemini Helium Low

| 方式 | タスク | 初回合格 | 最終合格 | 試行数 | 整形行数 | 整形文字数 | 出力トークン | 総秒数 | 初回失敗段階 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| JSONのみ | approval_workflow | PASS | PASS | 1 | 1250 | 36553 | 7558 | 21.0s | - |
| JSONのみ | crm_feature_extension | PASS | PASS | 1 | 1918 | 51195 | 12243 | 34.0s | - |
| JSONのみ | inventory_validation | PASS | PASS | 1 | 1278 | 34042 | 7392 | 21.0s | - |
| JSONのみ | invoice_billing | PASS | PASS | 1 | 1164 | 31614 | 6606 | 18.0s | - |
| JSONのみ | sla_analytics | PASS | PASS | 1 | 1350 | 36088 | 7663 | 22.0s | - |
| JSONのみ | subscription_proration | PASS | PASS | 1 | 2030 | 57339 | 12071 | 34.0s | - |
| UIはJSON・ロジックはDSL | approval_workflow | PASS | PASS | 1 | 475 | 13115 | 4170 | 13.0s | - |
| UIはJSON・ロジックはDSL | crm_feature_extension | PASS | PASS | 1 | 625 | 17353 | 5871 | 18.0s | - |
| UIはJSON・ロジックはDSL | inventory_validation | PASS | PASS | 1 | 437 | 11718 | 4394 | 13.0s | - |
| UIはJSON・ロジックはDSL | invoice_billing | PASS | PASS | 1 | 451 | 12067 | 4193 | 12.0s | - |
| UIはJSON・ロジックはDSL | sla_analytics | PASS | PASS | 1 | 555 | 15480 | 4404 | 13.0s | - |
| UIはJSON・ロジックはDSL | subscription_proration | PASS | PASS | 1 | 840 | 24055 | 7416 | 21.0s | - |
| すべてDSL | approval_workflow | PASS | PASS | 1 | 81 | 5298 | 2436 | 7.0s | - |
| すべてDSL | crm_feature_extension | PASS | PASS | 1 | 97 | 7077 | 3314 | 11.0s | - |
| すべてDSL | inventory_validation | PASS | PASS | 1 | 85 | 5082 | 2955 | 11.0s | - |
| すべてDSL | invoice_billing | PASS | PASS | 1 | 74 | 5345 | 2102 | 7.0s | - |
| すべてDSL | sla_analytics | PASS | PASS | 1 | 82 | 5434 | 2619 | 8.0s | - |
| すべてDSL | subscription_proration | PASS | PASS | 1 | 147 | 10964 | 5700 | 16.0s | - |
| すべてTS風DSL | approval_workflow | PASS | PASS | 1 | 138 | 5884 | 2851 | 10.0s | - |
| すべてTS風DSL | crm_feature_extension | PASS | PASS | 1 | 154 | 7534 | 3139 | 10.0s | - |
| すべてTS風DSL | inventory_validation | PASS | PASS | 1 | 131 | 4579 | 2206 | 8.0s | - |
| すべてTS風DSL | invoice_billing | PASS | PASS | 1 | 115 | 4859 | 2393 | 9.0s | - |
| すべてTS風DSL | sla_analytics | FAIL | PASS | 2 | 132 | 5607 | 4731 | 16.0s | 静的検証 |
| すべてTS風DSL | subscription_proration | PASS | PASS | 1 | 189 | 9474 | 4611 | 14.0s | - |

### Gemini Helium High

| 方式 | タスク | 初回合格 | 最終合格 | 試行数 | 整形行数 | 整形文字数 | 出力トークン | 総秒数 | 初回失敗段階 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| JSONのみ | approval_workflow | PASS | PASS | 1 | 1714 | 56450 | 17724 | 52.0s | - |
| JSONのみ | crm_feature_extension | PASS | PASS | 1 | 1924 | 51475 | 16917 | 50.0s | - |
| JSONのみ | inventory_validation | PASS | PASS | 1 | 1334 | 36162 | 15766 | 44.0s | - |
| JSONのみ | invoice_billing | PASS | PASS | 1 | 1635 | 50328 | 17395 | 52.0s | - |
| JSONのみ | sla_analytics | PASS | PASS | 1 | 1646 | 48646 | 17112 | 49.0s | - |
| JSONのみ | subscription_proration | PASS | PASS | 1 | 2917 | 82124 | 25216 | 72.0s | - |
| UIはJSON・ロジックはDSL | approval_workflow | PASS | PASS | 1 | 651 | 19468 | 13121 | 39.0s | - |
| UIはJSON・ロジックはDSL | crm_feature_extension | PASS | PASS | 1 | 626 | 17401 | 9951 | 30.0s | - |
| UIはJSON・ロジックはDSL | inventory_validation | PASS | PASS | 1 | 520 | 14641 | 9414 | 29.0s | - |
| UIはJSON・ロジックはDSL | invoice_billing | PASS | PASS | 1 | 706 | 21940 | 12336 | 37.0s | - |
| UIはJSON・ロジックはDSL | sla_analytics | PASS | PASS | 1 | 625 | 17982 | 11214 | 35.0s | - |
| UIはJSON・ロジックはDSL | subscription_proration | PASS | PASS | 1 | 1240 | 38340 | 19623 | 59.0s | - |
| すべてDSL | approval_workflow | PASS | PASS | 1 | 96 | 7072 | 14854 | 47.0s | - |
| すべてDSL | crm_feature_extension | PASS | PASS | 1 | 97 | 7120 | 10698 | 31.0s | - |
| すべてDSL | inventory_validation | PASS | PASS | 1 | 86 | 5232 | 13470 | 39.0s | - |
| すべてDSL | invoice_billing | PASS | PASS | 1 | 83 | 6413 | 8205 | 26.0s | - |
| すべてDSL | sla_analytics | PASS | PASS | 1 | 99 | 7283 | 12719 | 38.0s | - |
| すべてDSL | subscription_proration | PASS | PASS | 1 | 190 | 17124 | 19516 | 60.0s | - |
| すべてTS風DSL | approval_workflow | PASS | PASS | 1 | 146 | 6684 | 9335 | 29.0s | - |
| すべてTS風DSL | crm_feature_extension | PASS | PASS | 1 | 156 | 7567 | 6599 | 20.0s | - |
| すべてTS風DSL | inventory_validation | PASS | PASS | 1 | 142 | 5427 | 10995 | 34.0s | - |
| すべてTS風DSL | invoice_billing | PASS | PASS | 1 | 121 | 5813 | 9257 | 30.0s | - |
| すべてTS風DSL | sla_analytics | FAIL | PASS | 2 | 144 | 6880 | 13484 | 41.0s | 静的検証 |
| すべてTS風DSL | subscription_proration | PASS | PASS | 1 | 280 | 15668 | 15915 | 51.0s | - |

### DeepSeek V4.1 Flash 1214 Low

| 方式 | タスク | 初回合格 | 最終合格 | 試行数 | 整形行数 | 整形文字数 | 出力トークン | 総秒数 | 初回失敗段階 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| JSONのみ | approval_workflow | FAIL | PASS | 2 | 1592 | 51906 | - | 67.4s | 静的検証 |
| JSONのみ | crm_feature_extension | PASS | PASS | 1 | 1926 | 51490 | - | 26.5s | - |
| JSONのみ | inventory_validation | PASS | PASS | 1 | 1314 | 35969 | - | 14.7s | - |
| JSONのみ | invoice_billing | PASS | PASS | 1 | 1330 | 38039 | - | 32.1s | - |
| JSONのみ | sla_analytics | PASS | PASS | 1 | 1262 | 33149 | - | 32.8s | - |
| JSONのみ | subscription_proration | PASS | PASS | 1 | 2122 | 59257 | - | 48.6s | - |
| UIはJSON・ロジックはDSL | approval_workflow | PASS | PASS | 1 | 506 | 14349 | - | 18.9s | - |
| UIはJSON・ロジックはDSL | crm_feature_extension | PASS | PASS | 1 | 625 | 17346 | - | 14.1s | - |
| UIはJSON・ロジックはDSL | inventory_validation | FAIL | PASS | 2 | 427 | 11610 | - | 19.9s | 静的検証 |
| UIはJSON・ロジックはDSL | invoice_billing | PASS | PASS | 1 | 575 | 16425 | - | 13.3s | - |
| UIはJSON・ロジックはDSL | sla_analytics | PASS | PASS | 1 | 763 | 23754 | - | 39.8s | - |
| UIはJSON・ロジックはDSL | subscription_proration | PASS | PASS | 1 | 1058 | 30924 | - | 52.4s | - |
| すべてDSL | approval_workflow | FAIL | PASS | 2 | 88 | 5692 | - | 25.6s | ペイロード構文 |
| すべてDSL | crm_feature_extension | PASS | PASS | 1 | 97 | 7101 | - | 10.6s | - |
| すべてDSL | inventory_validation | PASS | PASS | 1 | 79 | 4788 | - | 14.6s | - |
| すべてDSL | invoice_billing | PASS | PASS | 1 | 71 | 4881 | - | 15.3s | - |
| すべてDSL | sla_analytics | FAIL | PASS | 2 | 70 | 4257 | - | 28.6s | ペイロード構文 |
| すべてDSL | subscription_proration | FAIL | PASS | 3 | 119 | 9737 | - | 39.8s | ペイロード構文 |
| すべてTS風DSL | approval_workflow | PASS | PASS | 1 | 148 | 6662 | - | 33.8s | - |
| すべてTS風DSL | crm_feature_extension | PASS | PASS | 1 | 156 | 7542 | - | 9.3s | - |
| すべてTS風DSL | inventory_validation | FAIL | PASS | 2 | 128 | 4445 | - | 12.5s | スキーマ・DSL構文 |
| すべてTS風DSL | invoice_billing | FAIL | PASS | 2 | 117 | 5033 | - | 35.3s | スキーマ・DSL構文 |
| すべてTS風DSL | sla_analytics | FAIL | PASS | 2 | 133 | 5507 | - | 18.4s | 静的検証 |
| すべてTS風DSL | subscription_proration | FAIL | PASS | 2 | 208 | 11371 | - | 48.3s | スキーマ・DSL構文 |

### DeepSeek V4.1 Flash 1214 High

| 方式 | タスク | 初回合格 | 最終合格 | 試行数 | 整形行数 | 整形文字数 | 出力トークン | 総秒数 | 初回失敗段階 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| JSONのみ | approval_workflow | FAIL | PASS | 2 | 1774 | 61773 | - | 110.2s | 静的検証 |
| JSONのみ | crm_feature_extension | PASS | PASS | 1 | 1929 | 51553 | - | 27.7s | - |
| JSONのみ | inventory_validation | PASS | PASS | 1 | 1220 | 31999 | - | 25.9s | - |
| JSONのみ | invoice_billing | PASS | PASS | 1 | 1191 | 32218 | - | 33.7s | - |
| JSONのみ | sla_analytics | PASS | PASS | 1 | 1520 | 43776 | - | 66.4s | - |
| JSONのみ | subscription_proration | PASS | PASS | 1 | 2513 | 69450 | - | 104.2s | - |
| UIはJSON・ロジックはDSL | approval_workflow | PASS | PASS | 1 | 650 | 19601 | - | 65.1s | - |
| UIはJSON・ロジックはDSL | crm_feature_extension | PASS | PASS | 1 | 630 | 17585 | - | 17.1s | - |
| UIはJSON・ロジックはDSL | inventory_validation | PASS | PASS | 1 | 477 | 13019 | - | 59.9s | - |
| UIはJSON・ロジックはDSL | invoice_billing | PASS | PASS | 1 | 533 | 15004 | - | 27.6s | - |
| UIはJSON・ロジックはDSL | sla_analytics | PASS | PASS | 1 | 704 | 20550 | - | 51.8s | - |
| UIはJSON・ロジックはDSL | subscription_proration | PASS | PASS | 1 | 1099 | 32772 | - | 83.2s | - |
| すべてDSL | approval_workflow | PASS | PASS | 1 | 78 | 5282 | - | 56.6s | - |
| すべてDSL | crm_feature_extension | PASS | PASS | 1 | 97 | 7101 | - | 22.1s | - |
| すべてDSL | inventory_validation | PASS | PASS | 1 | 93 | 5956 | - | 57.4s | - |
| すべてDSL | invoice_billing | FAIL | PASS | 2 | 63 | 4544 | - | 26.8s | ペイロード構文 |
| すべてDSL | sla_analytics | FAIL | PASS | 2 | 94 | 6787 | - | 80.1s | スキーマ・DSL構文 |
| すべてDSL | subscription_proration | FAIL | PASS | 2 | 143 | 11343 | - | 80.7s | ペイロード構文 |
| すべてTS風DSL | approval_workflow | PASS | PASS | 1 | 134 | 6220 | - | 34.1s | - |
| すべてTS風DSL | crm_feature_extension | PASS | PASS | 1 | 171 | 7637 | - | 11.8s | - |
| すべてTS風DSL | inventory_validation | PASS | PASS | 1 | 136 | 5160 | - | 32.1s | - |
| すべてTS風DSL | invoice_billing | PASS | PASS | 1 | 112 | 4433 | - | 11.1s | - |
| すべてTS風DSL | sla_analytics | PASS | PASS | 1 | 125 | 4996 | - | 19.6s | - |
| すべてTS風DSL | subscription_proration | PASS | PASS | 1 | 198 | 10262 | - | 46.5s | - |

## 検証結論と推奨アーキテクチャ

- `UIはJSON・ロジックはDSL` は初回完全合格 23/24、試行回数平均 1.04 と全モデル横断で最も安定しています。整形文字数は `JSONのみ` 比で平均 59.7% 減・中央値 64.9% 減、整形行数も平均 60.4% 減・中央値 61.3% 減です。
- `すべてDSL` は出力規模が最小水準で、Gemini Helium 系では Low・High ともに 6/6 の初回完全合格を達成し、出力トークンも `JSONのみ` 比で Low は 0.36 倍・High は 0.72 倍、総秒数は Low で 0.40 倍・High で 0.76 倍でした。
- `すべてDSL` の初回失敗 6 件はすべて DeepSeek 系に集中し、うち 5 件が S 式の閉じ括弧不足でした。モデル間の差が最も大きく出たのはこの括弧整合性です。
- `すべてTS風DSL` は総秒数が平均 24.4s・中央値 19.8s と最短で、文字数も `すべてDSL` の 0.99 倍と同等です。ただし初回失敗は 6/24 にとどまり、`:color` への式直書き 3 件と TS-DSL 構文制約エラー 3 件が発生したほか、Helium 系の入力トークンが `すべてDSL` の 1.32〜1.48 倍に増えました。
- `JSONのみ` は初回完全合格 22/24 と安定する一方、整形行数が `すべてDSL` の平均 17.26 倍・中央値 17.83 倍、文字数が平均 6.79 倍・中央値 8.00 倍に膨らみ、総秒数も平均 44.1s・中央値 34.0s と最長でした。
- 既定のアプリ編集・LLM 生成フォーマットには、モデルを問わず最も安定した `UIはJSON・ロジックはDSL` を推奨します。内部表現や高速・低トークン生成経路には `すべてDSL` を採用し、S 式括弧の自動補完または局所エラー提示を組み合わせることで、低推論モデルでの初回失敗も抑えられます。

## 再現コマンド

```sh
cargo run -p refinel-bench -- baseline
cargo run -p refinel-bench -- summarize --runs-dir crates/refinel-bench/results/runs
```
