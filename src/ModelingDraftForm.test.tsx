// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ModelingDraftForm } from "./ModelingDraftForm";

it("requires a valid migration window and drops disabled migration data", () => {
  const submit = vi.fn();
  const { unmount } = render(
    <ModelingDraftForm busy={false} onSubmit={submit} />,
  );
  const fill = (label: string, value: string) => {
    fireEvent.change(screen.getByLabelText(label), { target: { value } });
  };
  fireEvent.click(screen.getByText("生成建模草稿"));
  fill("来源表", "src.orders");
  fill("目标表（本地候选）", "draft.orders");
  fill("数据粒度", "每单一行");
  fill("调度及水位计划", "每日 02:00");
  fill("源数据过滤条件", "id > 0");
  fill("主键字段（逗号分隔）", "id");
  fill("目标字段", "id");
  fill("来源字段", "id");
  fill("字段类型", "BIGINT");
  fill("字段说明", "订单主键");
  const toggle = screen.getByLabelText(/附上存量迁移/);
  const save = screen.getByText("校验词根并生成本地交付包");
  fireEvent.click(toggle);
  fireEvent.click(save);
  expect(submit).not.toHaveBeenCalled();
  fill("现有节点（含环境和项目）", "dev.orders.old");
  fill("候选节点（含环境和项目）", "dev.orders.new");
  fill("回填起始日（含）", "2026-01-02");
  fill("回填结束日（不含）", "2026-01-01");
  fill("分批策略及上次成功水位", "每日一批");
  fill("核对指标与允许偏差", "缺失为零");
  fill("切换窗口、上下游和通过条件", "对账后次日零时");
  fill("回滚触发条件与旧版本恢复点", "缺失时恢复上版");
  fill("回滚负责人", "值班人");
  fireEvent.click(save);
  expect(submit).not.toHaveBeenCalled();
  fill("回填结束日（不含）", "2026-01-03");
  fireEvent.click(save);
  expect(submit.mock.calls[0][0].migration.windowEnd).toBe("2026-01-03");
  fireEvent.click(toggle);
  fireEvent.click(save);
  expect(submit.mock.calls[1][0]).not.toHaveProperty("migration");
  unmount();
});
