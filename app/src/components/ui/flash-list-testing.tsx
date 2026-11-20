// A fake FlashList for the tests of the screens that render a list. FlashList is native:
// the fake one draws every row, oldest first, in a ScrollView with the test id
// `flash-list`. Each row has the test id `cell-<key>`, and a `scrollToTop` event on the
// list calls `onStartReached`. A test mocks the package with this module:
//
//   jest.mock("@shopify/flash-list", () => jest.requireActual("@/components/ui/flash-list-testing"));
//
// It imports no module of the app, so the mock can load before them. Only test files
// import this module.

import { jest } from "@jest/globals";
import { type ReactNode, type Ref, useImperativeHandle } from "react";
import { type NativeScrollEvent, type NativeSyntheticEvent, ScrollView, View } from "react-native";

/** The `scrollToIndex` of every fake list. A test clears it before each case. */
export const mockScrollToIndex = jest.fn<(params: unknown) => Promise<void>>(() =>
  Promise.resolve(),
);

/** The scroll methods of FlashList that the screens call. */
interface MockListRef {
  readonly scrollToEnd: (params: unknown) => void;
  readonly scrollToIndex: (params: unknown) => Promise<void>;
}

/** The props of FlashList that the fake list reads. */
export interface FlashListProps {
  readonly data: readonly string[];
  readonly renderItem: (info: { item: string; index: number }) => ReactNode;
  readonly keyExtractor: (item: string) => string;
  readonly onScroll?: (event: NativeSyntheticEvent<NativeScrollEvent>) => void;
  readonly onStartReached?: () => void;
  readonly ref?: Ref<MockListRef>;
}

/** The fake FlashList. */
export function FlashList({ ref, ...props }: FlashListProps) {
  useImperativeHandle(ref, () => ({
    scrollToEnd: () => undefined,
    scrollToIndex: mockScrollToIndex,
  }));
  return (
    <ScrollView testID="flash-list" onScroll={props.onScroll} onScrollToTop={props.onStartReached}>
      {props.data.map((item, index) => (
        <View key={props.keyExtractor(item)} testID={`cell-${item}`}>
          {props.renderItem({ item, index })}
        </View>
      ))}
    </ScrollView>
  );
}
