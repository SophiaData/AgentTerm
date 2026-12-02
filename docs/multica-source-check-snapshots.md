# PR检查快照：补读与口径修正

固定Multica提交`35b54a3742bb51bdf5ffa688655367ec98044862`。主线程实际查看`server/internal/integrations/ghsnapshot/snapshot.go:1–398`，以及`client.go:217–307`，按粗读记录，不增加全文ACK。文件哈希与实际行段见`backups/multica-source-read-20261201/check-snapshot-correction.json`。未调用GitHub或读取运行配置，未执行测试。

## 对冻结报告的修正

[审核补充分册](multica-coarse-review-supplement.md)把未读项称作“GraphQL检查分页”。该名称没有源码依据，补读后应更正：**此处实现使用GitHub REST分页**，不是GraphQL。原分册保留冻结证据，此篇作为后续权威修正。也不能由本模块不存在reviewDecision字段推断全仓没有评审功能。

## 获取过程与失败处理

- `FetchPRSnapshot`（snapshot.go:113）先读PR获取head，随后按该head读取`check-runs?filter=latest`与commit status。check ID/name/head缺失或不符、ID重复、status context空或重复，均拒绝本次快照。
- `fetchSnapshotPages`（297）自行拼接同API路径的页号，每页100、最多100页，不跟随服务返回的分页URL。必须有有效非负total_count和数组；各页count变化、累计数量超报数、提前空页、超过页数上限均报错，不把截断集合提交为完整检查结果。
- 分页不是同head结果的事务快照：条目在分页期间变化但总数不变时，计数一致本身不能证明没有遗漏。重复ID检查与最后重读head能发现一部分变化，不应宣称完全消除了竞态。
- 读取结束再次取PR；head变化则丢弃结果。服务写入时的head CAS及checks事务替换沿用审核补充分册§5。获取成功、写入成功、事件广播和页面新鲜度仍是不同步骤。
- 可选Actions权限允许进一步读取workflow runs。仅当同head、同workflow、同event有更新run，且新suite在当前快照有可证明的运行/结束状态时，才剔除被替代的cancelled旧suite；失败suite不被剔除。没有该权限不推测替代关系。
- `restGet`（client.go:229）用固定apiBase拼接内部路径；只接受200，正文限8MiB并检查额外一字节。429或满足条件的403形成限流错误，等待预算按Retry-After/Reset/默认值计算并限制1秒至5分钟。这里仅核调用与响应处理，未读token生成、apiBase配置和httpClient重定向策略，不扩大成全面外呼安全审查。

## Decided和检查成功不同

`PRSnapshot.Decided`（snapshot.go:46）用于决定是否继续有限追查：mergeability不能是UNKNOWN/空，已有checks的rollup不能是PENDING/EXPECTED/空，全部context必须completed。

这意味着：

1. mergeability已知且零checks、零contexts时，可以Decided=true；页面仍必须显示无检查，不能显示验证通过。
2. 所有context结束但存在失败时，也可以Decided=true；它说明已得到结果，不表示结果成功。
3. mergeability为CONFLICTING但已知，也不因“冲突”单独让Decided为false；能否合并仍需单独判。
4. rollup把success/neutral/skipped算SUCCESS；空或未知conclusion回到PENDING，标准化后可能重新标queued。AgentTerm的必需测试必须按自身清单和版本逐一核验，不能直接采用聚合SUCCESS作上线门禁。

## 对实施清单的影响

关联P13/P14/P22及A03/A04：运行结束、检查集合完整性、检查结果、PR可合并、独立评审和人工上线批准分别展示。旧head结果不为新head放行；未知、过期或缺失检查必须能看见；正常错误和限流不能悄悄清掉用户已看到的历史结果。

本次关闭了G02中的REST分页和Decided实现未知，未关闭完整reviewer调用方、必需审核规则、分支保护、部分SQL并发与提交后补偿。本文是源码参考和推理边界，非实际网络、故障注入或产品验收。
